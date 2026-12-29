/** Anything JSON holds. */
export type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

/** Where an open document is. */
export interface DocInfo {
  /** Its id: the same for everyone while it is open. The other calls take it. */
  doc: string;
  /** Its kind (`curation`). */
  kind: string;
  /** Its file or folder. */
  path: string;
  /** One more with every change; a save does not change it. */
  revision: number;
  /** Whether it has edits its file does not. */
  unsaved: boolean;
  can_undo: boolean;
  can_redo: boolean;
}

/** A document: where it is, and what it holds (`body`, as its kind says). */
export interface Doc {
  info: DocInfo;
  body: any;
}

/** Who did something, and through what (`app`, `mcp`, `panel:<id>`). */
export interface By {
  by: string;
  via: string;
}

/** What `next` answers. After `missed`, read again what is shown. */
export type Event =
  | { changed: "doc"; info: DocInfo; by: By; edits: any[]; made: any[]; closed: boolean }
  | { changed: "run"; run: string; state: any }
  | { changed: "missed"; events: number }
  | { changed: "value"; name: string; value: any; by: string };

/** What `watch` is told of. */
export interface Watched {
  /** Open documents, by id. */
  docs?: string[];
  /** Every open document, also those opened later. */
  all_docs?: boolean;
  /** Runs, by id. */
  runs?: string[];
  /** Shared values, by name. */
  values?: string[];
}

/** The app's colours, as `#rrggbb`. Ask in `render`: they follow the theme. */
export interface Colors {
  dark: boolean;
  panel: string;
  raised: string;
  control: string;
  border: string;
  text: string;
  text_muted: string;
  accent: string;
  on_accent: string;
  success: string;
  warning: string;
  danger: string;
  info: string;
  /** Colours for things told apart, in order. */
  data: string[];
}

/** Makes a call of the app: one of its own (`curation.units`) or of the runtime (`sources`), by the name listed in `calls` of panel.json. Answered off the UI thread. */
export function ask(method: string, body?: Json): Promise<any>;
/** Opens the document of `kind` at `path`, the same one for everyone who opens it. Lists `doc.open`. */
export function open_document(kind: string, path: string): Promise<Doc>;
/** The document as it is now. Lists `doc.get`. */
export function read_document(doc: string): Promise<Doc>;
/** Applies `edits` together, or none of them; `made` says what each made. With `if_revision`: only when nobody changed the document since. Lists `doc.apply`. */
export function edit_document(doc: string, edits: Json[], if_revision?: number): Promise<{ info: DocInfo; made: any[] }>;
/** Takes the last edit back, whoever made it. Lists `doc.undo`. */
export function undo(doc: string): Promise<Doc>;
/** Puts back what was undone last. Lists `doc.undo`. */
export function redo(doc: string): Promise<Doc>;
/** Writes the document to its file. Lists `doc.save`. */
export function save(doc: string): Promise<Doc>;
/** Throws the unsaved edits away, everybody's. Lists `doc.discard`. */
export function discard(doc: string): Promise<Doc>;
/** Says this panel is done with the document. What a panel opened is closed with it. Lists `doc.close`. */
export function close_document(doc: string): Promise<void>;
/** Starts watching; the answer is for `next`. Documents and runs list `subscribe`; values need nothing. */
export function watch(what: Watched): Promise<number>;
/** The next event of a watch, when it comes; null once the watch ended. Ask again in a loop: waiting costs nothing. */
export function next(watch: number): Promise<Event | null>;
/** Ends a watch: its `next` answers null. */
export function unwatch(watch: number): void;
/** The names of the values the app shares with its panels (the current selection, the open file). */
export function values(): string[];
/** A shared value, as it is now. */
export function value(name: string): any;
/** Sets a shared value: the app's own screens and the other panels follow. */
export function set_value(name: string, value: Json): void;
/** Tells the user something, in the status bar. */
export function notify(message: string): void;
/** The app's colours. */
export function colors(): Colors;
/** Puts text on the clipboard. */
export function copy(text: string): void;
