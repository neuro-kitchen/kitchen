// The open documents, whatever their kind: who changed each last, with undo and save.
import { View, div } from "gpui-kit";
import { h_flex, v_flex, Button } from "gpui-base";
import { ask, colors, next, save, undo, watch } from "kitchen";

export default class OpenFiles extends View {
  // State is set here, not in class fields
  init(_props, cx) {
    this.docs = new Map(); // by id: { info, by }
    this.message = "Reading…";
    cx.spawn(async (cx) => {
      try {
        const { docs } = await ask("docs");
        for (const info of docs) this.docs.set(info.doc, { info, by: null });
        this.message = null;
        cx.notify(); // draw again: what is shown changed
        await this.follow(cx);
      } catch (error) {
        this.message = error.message;
        cx.notify();
      }
    });
  }

  // Waits for what anybody does: this panel, the app's own screens, an agent
  async follow(cx) {
    const events = await watch({ all_docs: true });
    for (let event; (event = await next(events)); ) {
      if (event.changed !== "doc") continue;
      const { info, by, edits, closed } = event;
      if (closed) this.docs.delete(info.doc);
      else this.docs.set(info.doc, { info, by: edits.length ? by : this.docs.get(info.doc)?.by });
      cx.notify();
    }
  }

  act(work, cx) {
    cx.spawn(async (cx) => {
      try {
        await work();
        this.message = null;
      } catch (error) {
        this.message = error.message;
      }
      cx.notify();
    });
  }

  button(id, text, enabled, click) {
    const c = colors();
    return Button.new(id)
      .h(24).px(8).rounded(5).items_center().justify_center().text_sm()
      .border(1).border_color(c.border).bg(c.control).text_color(c.text)
      .disabled(!enabled)
      .when(!enabled, (el) => el.opacity(0.4))
      .on_click((_event, cx) => click(cx))
      .child(text);
  }

  row({ info, by }) {
    const c = colors();
    const name = info.path.split(/[/\\]/).pop();
    return h_flex().id(`doc-${info.doc}`).gap(6).p(8).border_b(1).border_color(c.border)
      .child(v_flex().flex_1().min_w(0)
        .child(div().text_sm().text_color(c.text).child(info.unsaved ? `${name} (not saved)` : name))
        .child(div().text_xs().text_color(c.text_muted).child(by ? `${by.by}, in ${by.via}` : info.kind)))
      .child(this.button(`undo-${info.doc}`, "Undo", info.can_undo, (cx) => this.act(() => undo(info.doc), cx)))
      .child(this.button(`save-${info.doc}`, "Save", info.unsaved, (cx) => this.act(() => save(info.doc), cx)));
  }

  render(_cx) {
    const c = colors();
    const rows = [...this.docs.values()];
    const message = this.message ?? (rows.length ? null : "No document is open.");
    return v_flex().size_full().bg(c.panel)
      .children(rows.map((doc) => this.row(doc)))
      .when(message !== null, (el) => el.child(div().p(8).text_sm().text_color(c.text_muted).child(message)));
  }
}
