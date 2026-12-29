//! The calls of a caller that was let in: what it may ask, one stream per call, and how a call
//! ends when nobody waits for it any more. The same for WebTransport and for TCP ([`crate::http`]).

use std::sync::Arc;

use kitchen_client::{Answer, Caller, Cancel, Event, Events, Reply, Request, RuntimeError};
use kitchen_network::auth::Peer;
use kitchen_wire::pb;
use prost::Message;

use crate::server::State;
use crate::sessions::Session;
use crate::{MAX_REQUEST, frames};

/// The code a stream is reset or stopped with when its call is no longer wanted.
pub(crate) fn unwanted_code() -> wtransport::VarInt {
    wtransport::VarInt::from_u32(1)
}

/// Asks a call's work to stop when whoever waits for it goes: the task answering it was dropped.
struct StopOnDrop(Cancel);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Answers the call on one stream: one answer, or an answer per event for a subscription. The
/// stream being reset or stopped by the caller, or lost with its session, stops the work.
pub(crate) async fn serve(
    state: &Arc<State>,
    peer: &Arc<Peer>,
    session: &Arc<Session>,
    send: &mut wtransport::SendStream,
    recv: &mut wtransport::RecvStream,
) {
    let bytes = match frames::read(recv, MAX_REQUEST).await {
        Ok(bytes) => bytes,
        Err(e) => return finish(send, &refusal(RuntimeError::Invalid(format!("not a request: {e}")))).await,
    };
    send.set_priority(priority(&bytes));
    if is_subscribe(&bytes) {
        let events = tokio::select! {
            events = subscribe(state, peer, &bytes) => events,
            () = unwanted(send, recv) => return,
        };
        return match events {
            Ok(events) => tell(events, send, recv).await,
            Err(e) => finish(send, &refusal(e)).await,
        };
    }
    let answer = tokio::select! {
        answer = answer(state, peer, Some(session), &bytes) => answer,
        () = unwanted(send, recv) => {
            let _ = send.reset(unwanted_code());
            return;
        }
    };
    finish(send, &answer).await;
}

fn refusal(e: RuntimeError) -> pb::Answer {
    kitchen_wire::encode_answer(&Err(e))
}

async fn finish(send: &mut wtransport::SendStream, answer: &pb::Answer) {
    if frames::write(send, &answer.encode_to_vec()).await.is_ok() {
        let _ = send.finish().await;
    }
}

/// Waits until the caller takes its call back: it reset its side of the stream or stopped ours, or
/// the session is gone. A caller that only finished its side still waits for the answer.
async fn unwanted(send: &mut wtransport::SendStream, recv: &mut wtransport::RecvStream) {
    let reset = async {
        let mut rest = [0u8; 64];
        loop {
            match recv.read(&mut rest).await {
                Ok(Some(_)) => {}
                Ok(None) => std::future::pending().await,
                Err(_) => return,
            }
        }
    };
    tokio::select! {
        _ = send.stopped() => {}
        () = reset => {}
    }
}

/// Sends `events` as they come, one answer each, until either side ends it. A caller that reads
/// slowly fills the stream, then the subscription's queue, which says what it left out.
async fn tell(mut events: Events, send: &mut wtransport::SendStream, recv: &mut wtransport::RecvStream) {
    loop {
        let event = tokio::select! {
            event = events.next() => event,
            () = unwanted(send, recv) => return,
        };
        let Some(event) = event else {
            let _ = send.finish().await;
            return;
        };
        if frames::write(send, &event_answer(event).encode_to_vec()).await.is_err() {
            return;
        }
    }
}

/// An event as the answer that carries it.
pub(crate) fn event_answer(event: Event) -> pb::Answer {
    kitchen_wire::encode_answer(&Ok(Answer::Event { event }))
}

/// Whether an encoded request asks for more than one answer.
pub(crate) fn is_subscribe(bytes: &[u8]) -> bool {
    matches!(pb::Request::decode(bytes), Ok(pb::Request { call: Some(pb::request::Call::Subscribe(_)), .. }))
}

/// A call's answer stream's priority: answers that steer (a run's state, an edit, events, the
/// lists) go before views, and views before bulk (a result's bytes, a region), so a page stays
/// responsive while tiles stream. Among views the one asked last goes first (`SourceView.order`).
fn priority(bytes: &[u8]) -> i32 {
    use pb::request::Call;
    match pb::Request::decode(bytes).ok().and_then(|r| r.call) {
        Some(
            Call::ResultRead(_)
            | Call::ResultRange(_)
            | Call::ResultExport(_)
            | Call::SourceRange(_)
            | Call::Preview(_),
        ) => 0,
        Some(Call::SourceView(view)) => view_priority(view.order),
        _ => i32::MAX,
    }
}

/// Between bulk (0) and what steers (`i32::MAX`), rising with `order`: milliseconds in steps of 8,
/// which start again only every half year.
fn view_priority(order: u64) -> i32 {
    let steps = (order / 8) % (i32::MAX as u64 - 1);
    1 + i32::try_from(steps).unwrap_or(0)
}

/// Whether `peer` may make `request`: what changes something needs control. An app's own call
/// does too, unless `harmless` knows it as one that changes nothing.
fn allowed(peer: &Peer, request: &Request, harmless: impl Fn(&str) -> bool) -> Reply<()> {
    if !request.changes() || peer.can_control() {
        return Ok(());
    }
    if let Request::AppCall { method, .. } = request
        && harmless(method)
    {
        return Ok(());
    }
    Err(RuntimeError::Forbidden(format!(
        "{} may read only: running, cancelling, exporting, editing and the app's own calls need control",
        peer.name
    )))
}

/// Who makes an encoded call, the call, and the client's own key if it says it. The person is the one
/// let in; what they called through is theirs to say.
fn parse(peer: &Peer, bytes: &[u8]) -> Reply<(Caller, Request, String)> {
    let invalid = |e: String| RuntimeError::Invalid(format!("not a request: {e}"));
    let mut message = pb::Request::decode(bytes).map_err(|e| invalid(e.to_string()))?;
    let key = std::mem::take(&mut message.session);
    let (caller, request) = kitchen_wire::decode_request(message).map_err(|e| invalid(e.to_string()))?;
    let via = if caller.via.is_empty() { "remote".to_string() } else { caller.via };
    Ok((Caller::new(peer.name.clone(), via), request, key))
}

fn call_failed(e: tokio::task::JoinError) -> RuntimeError {
    RuntimeError::Io(format!("the call failed: {e}"))
}

/// One call's answer, made on the blocking pool; `session`: the one it came on (none over TCP, where
/// what a client opens is open until it closes it). Dropping this stops the work.
pub(crate) async fn answer(
    state: &Arc<State>,
    peer: &Arc<Peer>,
    session: Option<&Arc<Session>>,
    bytes: &[u8],
) -> pb::Answer {
    let (caller, request, key) = match parse(peer, bytes) {
        Ok(call) => call,
        Err(e) => return refusal(e),
    };
    if matches!(request, Request::Subscribe { .. }) {
        return refusal(RuntimeError::Unsupported("a subscription has many answers: call Watch".into()));
    }
    let (runtime, peer, session) = (state.runtime.clone(), peer.clone(), session.cloned());
    let stop = StopOnDrop(Cancel::default());
    let cancel = stop.0.clone();
    let result = tokio::task::spawn_blocking(move || {
        allowed(&peer, &request, |method| {
            // What the runtime does not tell of, or cannot, counts as a change
            let known = runtime.methods(&caller).map(|(methods, _)| methods).unwrap_or_default();
            known.iter().any(|m| m.name == method && !m.changes)
        })?;
        match session {
            Some(session) => session.call(&key, &caller, request, &cancel),
            None => runtime.call_from_client_cancellable(&caller, request, &cancel),
        }
    })
    .await
    .unwrap_or_else(|e| Err(call_failed(e)));
    kitchen_wire::encode_answer(&result)
}

/// The events an encoded subscription asks for, or why it is refused.
pub(crate) async fn subscribe(state: &Arc<State>, peer: &Arc<Peer>, bytes: &[u8]) -> Reply<Events> {
    let (caller, request, _) = parse(peer, bytes)?;
    let Request::Subscribe { watch } = request else {
        return Err(RuntimeError::Invalid("not a subscription".into()));
    };
    let runtime = state.runtime.clone();
    tokio::task::spawn_blocking(move || runtime.subscribe_from_client(&caller, watch))
        .await
        .unwrap_or_else(|e| Err(call_failed(e)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kitchen_network::pair::Permission;

    #[test]
    fn steering_answers_go_before_views_and_views_before_bulk() {
        let encode = |r: Request| kitchen_wire::encode_request(&Caller::new("a", "b"), &r).encode_to_vec();
        let id = kitchen_contract::ContentId::of_bytes(b"x");
        let range = Request::ResultRange {
            id: id.clone(),
            array: "0".into(),
            start: vec![0],
            size: vec![1],
            compression: String::new(),
        };
        assert!(priority(&encode(Request::RunWatch { run: "r".into() })) > priority(&encode(range)));
        assert!(priority(&encode(Request::Types)) > priority(&encode(Request::ResultRead { id: id.clone() })));
        let view = priority(&encode(Request::SourceView { view: Default::default() }));
        let edit = Request::DocApply { doc: "doc-1".into(), edits: vec![], if_revision: None };
        assert!(view < priority(&encode(edit)) && view > priority(&encode(Request::ResultRead { id })));
        // What is looked at now goes before what was scrolled past, and never before an edit
        let now = 1_798_500_000_000;
        assert!(view_priority(now + 16) > view_priority(now) && view_priority(now) > view_priority(0));
        assert!(view_priority(0) > 0 && view_priority(u64::MAX) < i32::MAX);
        let subscribe = encode(Request::Subscribe { watch: Default::default() });
        assert!(view < priority(&subscribe) && is_subscribe(&subscribe));
        assert!(!is_subscribe(&encode(Request::Docs)));
    }

    #[test]
    fn a_read_only_peer_reads_but_does_not_run() {
        let reader = Peer { name: "ben".into(), permission: Permission::Read, pairing_only: false };
        let none = |_: &str| false;
        let cancel = Request::RunCancel { run: "r".into() };
        assert!(matches!(allowed(&reader, &cancel, none), Err(RuntimeError::Forbidden(_))));
        assert!(allowed(&reader, &Request::Types, none).is_ok());
        let call = Request::AppCall { method: "hist.summary".into(), body: Default::default() };
        assert!(allowed(&reader, &call, none).is_err());
        assert!(allowed(&reader, &call, |method| method == "hist.summary").is_ok());
        let controller = Peer { permission: Permission::Control, ..reader };
        assert!(allowed(&controller, &cancel, none).is_ok());
    }
}
