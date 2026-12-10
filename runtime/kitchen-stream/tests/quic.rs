//! Frames over a real QUIC connection on this machine: deadline and datagram deliveries and the
//! app's own stream on one connection, each reaching its own receiver.

use std::time::Duration;

use kitchen_network::tls::{ServerIdentity, ServerTrust};
use kitchen_stream::quic::{self, Incoming};
use kitchen_stream::{Frame, unix_now_ns};
use tokio::sync::mpsc;

fn frame(stream: u16, sequence: u64, bytes: usize) -> Frame {
    Frame {
        stream,
        sequence,
        count: 1,
        sent_unix_ns: unix_now_ns(),
        data: samples(bytes / 4),
        ..Default::default()
    }
}

/// f32 samples a careless path changes (NaNs with payloads, -0.0, subnormals, infinities) and a
/// spread of other bit patterns, as bytes.
fn samples(n: usize) -> Vec<u8> {
    let awkward = [0x7fc0_0001u32, 0x7f80_0001, 0xffc0_1234, 0x8000_0000, 0, 1, 0x8000_0001, 0x7f80_0000, 0xff80_0000];
    (0..n)
        .map(|i| if i % 2 == 0 { awkward[(i / 2) % awkward.len()] } else { (i as u32).wrapping_mul(2_654_435_761) })
        .flat_map(u32::to_le_bytes)
        .collect()
}

async fn next(rx: &mut mpsc::Receiver<Frame>) -> Frame {
    tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("a frame in time").expect("open")
}

#[tokio::test(flavor = "multi_thread")]
async fn deliveries_and_app_streams_share_one_connection() {
    kitchen_network::set_service(kitchen_network::Service::DEFAULT);
    let mut tls = kitchen_network::tls::server_config(&ServerIdentity::SelfSigned { names: vec!["localhost".into()] })
        .expect("server TLS");
    tls.config.transport_config(quic::transport_config());
    let server = quinn::Endpoint::server(tls.config, "127.0.0.1:0".parse().unwrap()).unwrap();
    let mut client_config =
        kitchen_network::tls::client_config(&ServerTrust::Certificates(vec![tls.certificate])).expect("client TLS");
    client_config.transport_config(quic::transport_config());
    let mut client = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    client.set_default_client_config(client_config);

    let address = server.local_addr().unwrap();
    let (connecting, accepted) = tokio::join!(
        async { client.connect(address, "localhost").unwrap().await.unwrap() },
        async { server.accept().await.unwrap().await.unwrap() },
    );
    let (to_device, device) = (connecting, accepted);

    // The device: its own protocol on a stream, stream 1 with a deadline, stream 2 as datagrams
    let mut app = quic::open_app_stream(&device).await.unwrap();
    app.write_all(b"tap opened").await.unwrap();
    app.finish().unwrap();
    let (deadline_tx, deadline_rx) = mpsc::channel(16);
    let (datagram_tx, datagram_rx) = mpsc::channel(16);
    tokio::spawn(quic::send_with_deadline(device.clone(), deadline_rx, 500));
    tokio::spawn(quic::send_datagrams(device.clone(), datagram_rx, 500));

    // The viewer: one Incoming; stream 2's first frame arrives before anyone asks for it
    let incoming = Incoming::start(to_device.clone(), 1 << 20, 500);
    datagram_tx.send(frame(2, 0, 5000)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut ones = incoming.frames(1);
    let mut twos = incoming.frames(2);
    for i in 0..3 {
        deadline_tx.send(frame(1, i, 300)).await.unwrap();
    }
    datagram_tx.send(frame(2, 1, 5000)).await.unwrap();

    let mut stream = incoming.next_app_stream().await.expect("the app's stream");
    assert_eq!(stream.read_to_end(1024).await.unwrap(), b"tap opened");
    let mut sequences: Vec<u64> = Vec::new();
    for _ in 0..3 {
        let f = next(&mut ones).await;
        assert_eq!((f.stream, &f.data), (1, &samples(75)), "every bit");
        sequences.push(f.sequence);
    }
    sequences.sort_unstable();
    assert_eq!(sequences, [0, 1, 2], "each frame on its own stream: any order, none lost");
    for i in 0..2 {
        let f = next(&mut twos).await;
        assert_eq!((f.stream, f.sequence, f.data), (2, i, frame(2, i, 5000).data), "sliced and put back");
    }
    assert_eq!(incoming.dropped(), 0);
}
