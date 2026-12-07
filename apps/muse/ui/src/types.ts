// The shapes the native side hands this page: the boot payload written into
// the document, and the reply of every command.

export type Artifact = {
  artifact_ref: string;
  title: string;
  kind?: string | null;
  format?: string | null;
  target_kind?: string | null;
  slug?: string | null;
  updated_at_ms?: number | null;
  pinned: boolean;
  can_open: boolean;
  can_share: boolean;
};

// `armed` is the space whose unshare press the app has armed: the page paints
// the confirm from the app's own arm, never from a local flag that could drift.
export type LibrarySnapshot = {
  artifacts: Artifact[];
  total: number;
  armed?: string | null;
  delete_armed?: string | null;
  /// `loaded` separates an account with no artifacts from a listing nothing
  /// has read yet: the shell can be the only surface, and there no native
  /// paint fills the held rows.
  loaded?: boolean;
};

// One Goals roster or Tracking row, projected by the bridge. Only these
// fields reach the page; a row always has a title.
export type ListingItem = {
  id?: string | null;
  title: string;
  body?: string | null;
  kind?: string | null;
  category?: string | null;
  kicker?: string | null;
  stamp?: string | null;
  /// The service's own emoji for the row (Ideas); the page falls back to
  /// the native default when it is absent.
  icon?: string | null;
};

export type GoalsSnapshot = {
  goals: ListingItem[];
  goals_total: number;
  tracking: ListingItem[];
  tracking_total: number;
  tracking_error?: string | null;
  /// `loaded` separates an account with no goals from a roster nothing has
  /// read yet: the shell can be the only surface, where no native paint fills
  /// the held rows.
  loaded?: boolean;
};

// The Ideas roster, with `loaded` separating an account with no ideas from a
// page that has not read them yet.
export type IdeasSnapshot = {
  ideas: ListingItem[];
  total: number;
  loaded: boolean;
  error?: string | null;
};

// One Search result: the conversation it belongs to, and the native label's
// parts (icon, title, and the kicker/kind/stamp line).
export type SearchRow = {
  id: string;
  icon: string;
  title: string;
  meta: string;
  image_url: string;
};

// The search as the web view opens it: the query this page ran, and the rows
// the native search painted for it.
export type SearchSnapshot = {
  query: string;
  rows: SearchRow[];
  total: number;
  loaded: boolean;
  error?: string | null;
};

// One memory hit as both windows paint it: the service's own address (the only
// string `memory.get` accepts), the passage's words, and the source the hit
// named.
export type MemoryRow = {
  memory_uri: string;
  text: string;
  source: string;
};

// One opened passage. `found: false` is the service's answer about an address
// it no longer holds, so `reason` is data the page prints rather than an error.
export type MemoryEntryView = {
  memory_uri: string;
  found: boolean;
  text: string;
  source: string;
  reason?: string | null;
};

// The memory read as both windows hold it: the query, the ranked hits, the one
// opened passage, and the native page's own sentence for all three.
export type MemorySnapshot = {
  query: string;
  rows: MemoryRow[];
  recognized: number;
  skipped: number;
  loaded: boolean;
  searching: boolean;
  error?: string | null;
  entry?: MemoryEntryView | null;
  sentence: string;
};

// One event on the agenda the calendar connector read.
export type CalendarRow = {
  title: string;
  when: string;
  calendar: string;
};

// One calendar discovery named, as the picker offers it.
export type CalendarChoice = {
  name: string;
  path: string;
};

// An event creation staged in the app's own memory, before any request exists.
export type CalendarStage = {
  title: string;
  when: string;
  calendar: string;
  // The exact calendar path the approving PUT targets.
  calendar_path: string;
};

// The calendar page as both windows hold it. No field can carry the session's
// password: the app keeps that in process memory and never answers it back.
export type CalendarSnapshot = {
  host: string;
  port: number;
  username: string;
  path: string;
  linked: boolean;
  rows: CalendarRow[];
  calendars: number;
  unread: number;
  loaded: boolean;
  busy: boolean;
  error?: string | null;
  // The calendars the last read named, and the path the picker holds.
  choices?: CalendarChoice[];
  selected?: string;
  staged?: CalendarStage | null;
  added?: string | null;
  // The presses' own refusals, kept apart from `error` (the agenda read).
  stageError?: string | null;
  addError?: string | null;
  sentence: string;
};

// One message header from the inbox.
export type MailRow = {
  from: string;
  subject: string;
  date: string;
  uid: number;
};

// One message's real plain-text body, as the crate fetched it.
export type MailBody = {
  uid: number;
  from: string;
  subject: string;
  text: string;
  bytes: number;
  truncated: boolean;
};

// A message staged in memory, before any socket opens.
export type MailStage = {
  to: string;
  subject: string;
  body: string;
  bytes: number;
};

// The mail page as both windows hold it, with the same rule about passwords.
export type MailSnapshot = {
  host: string;
  port: number;
  username: string;
  linked: boolean;
  rows: MailRow[];
  inbox: string;
  loaded: boolean;
  busy: boolean;
  error?: string | null;
  // The opened message, kept apart from the inbox read's failure so "the body
  // could not be read" never reads as "no mail".
  body?: MailBody | null;
  opening?: boolean;
  openError?: string | null;
  bodySentence?: string;
  staged?: MailStage | null;
  sent?: string | null;
  // The presses' own refusals, kept apart from `error` (the inbox read).
  stageError?: string | null;
  sendError?: string | null;
  sentence: string;
};

// One contact as the CardDAV listing returned it: the card's own name, first
// address and organization, plus the href that opens it.
export type ContactRow = {
  name: string;
  email: string;
  organization: string;
  href: string;
};

// One contact's real fields, as the vCard carried them.
export type ContactCard = {
  href: string;
  uid: string;
  name: string;
  emails: string[];
  phones: string[];
  organization: string;
  title: string;
  note: string;
};

// One address book the service named.
export type ContactsBook = {
  name: string;
  path: string;
};

// The contacts page as both windows hold it. No field can carry the session's
// password: the app keeps that in process memory and never answers it back.
// One card staged in memory: the fields typed, and the address book the
// approving PUT will write to.
export type ContactStage = {
  name: string;
  email: string;
  phone: string;
  book: string;
  book_path: string;
};

export type ContactsSnapshot = {
  host: string;
  port: number;
  username: string;
  path: string;
  linked: boolean;
  books: ContactsBook[];
  rows: ContactRow[];
  unread: number;
  loaded: boolean;
  busy: boolean;
  error?: string | null;
  // The opened card, kept apart from the listing's failure so a card that
  // could not be read never reads as "no contacts".
  detail?: ContactCard | null;
  opening?: boolean;
  openError?: string | null;
  // The book a staged card is created in, and the card itself before
  // approval: nothing leaves the process until Add contact is pressed.
  selected?: string;
  staged?: ContactStage | null;
  added?: string | null;
  // The presses' own refusals, kept apart from `error` (the books read).
  stageError?: string | null;
  addError?: string | null;
  // An edit staged in memory: the card, its new name and organization, and
  // the two fields the approving If-Match PUT will rewrite. Nothing leaves the
  // process until Save edit is pressed.
  stagedEdit?: ContactEditStage | null;
  edited?: string | null;
  editError?: string | null;
  sentence: string;
  detailSentence?: string;
};

export type ContactEditStage = {
  href: string;
  name: string;
  organization: string;
};

// One Feed card: the native page's own meta line, relative time, action
// label and graphic rule. `widget_html` is service markup for the card's
// frame; `widget_text` is the extracted text the native page falls back to.
export type FeedCard = {
  id: string;
  icon: string;
  meta: string;
  title: string;
  when: string;
  body: string;
  action: string;
  why: string;
  image_url: string;
  widget_html: string;
  widget_text: string;
  live: boolean;
};

// The feed as the web view opens it: the generating prompt, the service's
// generation line, and the cards.
export type FeedSnapshot = {
  cards: FeedCard[];
  prompt: string;
  prompt_id?: string;
  status: string;
  total: number;
  loaded: boolean;
  error?: string | null;
};

// One result of the Feed's own search: the unit the service matched, with
// the fields its card prints and nothing it did not send.
export type FeedSearchUnit = {
  unit_id: string;
  title: string;
  kicker: string;
  body_md: string;
  category: string;
  emoji: string;
  edition_kind: string;
  edition_local_date: string;
  seen: boolean;
  origin: string;
};

// The search's answer: the query the app ran and the units it matched. A
// refusal rejects with a sentence instead.
export type FeedSearchAnswer = {
  query: string;
  units: FeedSearchUnit[];
};

// One unit read on its own: the fields the bridge projects for `feed.unit`.
// The service's markup, icon URL and ids stay on the native side; the body is
// plain text here.
export type FeedUnitDetail = {
  unit_id: string;
  title: string;
  kicker: string;
  body_md: string;
  category: string;
  emoji: string;
  edition_kind: string;
  edition_local_date: string;
  position: number;
  seen: boolean;
  origin: string;
  why: string;
  attachment_kind: string;
  image_url: string;
  social_source_name: string;
  social_source_icon_url: string;
};

// The unit read's answer. A refusal rejects with a sentence instead.
export type FeedUnitAnswer = {
  unit: FeedUnitDetail;
};

// One Threads row: the group header, the snippet-and-clock line and the
// side/pin flags are computed natively, so the page cannot word a row
// differently from the list beside it.
export type ThreadRow = {
  id: string;
  title: string;
  meta: string;
  group: string;
  unread: number;
  pinned: boolean;
  side: boolean;
  /// Archived: the service stopped listing the session and the app's own
  /// memory put the row back, so it files under "Archived" and offers
  /// Unarchive.
  archived: boolean;
};

// The conversation listing, with `loaded` separating an account with no
// conversations from a page that has not read them yet.
export type ThreadsSnapshot = {
  threads: ThreadRow[];
  total: number;
  loaded: boolean;
  error?: string | null;
  /// The row whose Delete press is armed. The app owns the arming, so the page
  /// paints the confirmation it is told about instead of keeping its own.
  armed?: string | null;
};

// One Tasks row: the native page's own words, so the two renderers agree.
export type TaskRow = { id: string; label: string };

// `loaded` is the difference between an empty account and a page that has
// not read it yet, which the row lists alone cannot make.
export type TasksSnapshot = {
  schedules: TaskRow[];
  runs: TaskRow[];
  local: TaskRow[];
  loaded: boolean;
  error?: string | null;
};

// One picture staged in the app's composer, as its chip reads it: the name,
// the pixel size and the byte count. The bytes never cross the channel -- the
// page asks the app to paste, and the app's own send carries the picture.
export type StagedChip = {
  name: string;
  width: number;
  height: number;
  bytes: number;
};

// One outcome word a pending approval offers: the service's own word and the
// native label, so the page cannot invent a sixth or reword one of the five.
export type ApprovalChoice = { word: string; label: string };

// One pending approval, projected from the same list the native panel paints:
// the native headline, the service's summary and detail rows verbatim.
export type ApprovalCard = {
  id: string;
  headline: string;
  summary: string;
  details: string[];
  choices: ApprovalChoice[];
};

// The approvals the panel last painted. `loaded` separates "the service
// reports none waiting" from "nothing has been read yet", and `note` carries
// the panel's own link-first sentence.
export type ApprovalsView = {
  cards: ApprovalCard[];
  loaded: boolean;
  note?: string | null;
};

// The run the account has next, as Upcoming names it: the schedule's own title
// and the app's own word for the distance, never a time this page computed.
export type NextRun = { title: string; when: string };

// Upcoming's own payload: the next run the last Tasks read named and the
// approvals the panel last painted. `schedules_loaded` separates "nothing is
// scheduled" from "no listing has been read yet".
export type UpcomingSnapshot = {
  next_run: NextRun | null;
  schedules_loaded: boolean;
  approvals: ApprovalsView;
};

// One transcript row, in the three shapes the native list builds: a day
// divider, a message, or a service notice. `id` is the service's own message
// id, which is what lets a reply that grows keep its element.
export type ChatRow = {
  kind: "day" | "message" | "notice";
  id: string;
  role: "user" | "assistant" | "";
  text: string;
  day: string;
  sent_at?: string | null;
  attachments: string[];
  options: string[];
  selected?: string | null;
  // The turn this message answers, named the way the transcript shows it:
  // the quoted text capped to a line, never a bare id.
  reply_to?: string | null;
};

// The Chat surface as this window opens it: the open thread, the rows the
// native transcript last built, and the composer's status line. `loaded`
// separates a thread nobody has read yet from an empty one.
// The chat's turn menu as the app offers it: the press's own label (the
// native button's words) and whether the latest turn is armed for the
// confirming press. The arming lives in the app, never here.
export type TurnMenu = {
  delete_label: string;
  armed: boolean;
};

export type ChatComposer = { draft: string; dictating: boolean };

// One model the listing offers: the service's id (what a pick names) and the
// name the composer prints.
export type ChatModelOption = {
  id: string;
  display_name?: string | null;
};

// The composer's model picker, as the service last answered it. `selected` is
// the id a pick names (`auto/auto` on this account); `display_name` is the name
// the composer prints ("Auto"). `available` may be empty -- that is the
// service saying it lists no alternatives, and the picker then shows the one
// selection it holds rather than nothing at all.
export type ChatModel = {
  selected?: string | null;
  display_name?: string | null;
  available: ChatModelOption[];
  loaded: boolean;
};

export type ChatSnapshot = {
  thread?: string | null;
  title: string;
  account: string;
  status?: string | null;
  // Whether the app has a send in flight: the flag the native card swaps
  // Send for Stop on, so the page swaps the same circle.
  sending?: boolean;
  // Pictures staged in the app's composer, the open thread's unread count
  // from the service listing, and the pending approvals the panel painted.
  staged?: StagedChip[];
  unread?: number;
  approvals?: ApprovalsView;
  turn?: TurnMenu;
  // The composer the page and the native window share: the draft, typed in
  // either one or dictated into the native window, and whether a take is
  // running.
  composer?: { draft: string; dictating: boolean };
  // The model the app holds, the alternatives the service listed, and the flag
  // that separates "no listing yet" from "no alternatives".
  model?: ChatModel;
  rows: ChatRow[];
  loaded: boolean;
  error?: string | null;
};

// The saved account link as the Settings page shows it: paths only, never the
// session jar's contents.
export type SettingsLink = {
  linked: boolean;
  interpreter: string;
  session_folder: string;
};

// The updater's last answer, with the native card's own labels: the page
// offers the press the native window offers, in the same words.
export type SettingsUpdates = {
  appimage: boolean;
  status: string;
  busy: boolean;
  staged: boolean;
  check_label: string;
  action_label?: string | null;
};

// One policy row: the service's own label and value, plus the flip the chat
// panel offers when it offers one at all.
export type PolicyRow = {
  label: string;
  value: string;
  flip?: string | null;
};

// The policy the chat panel last read. `loaded` separates a panel that has not
// read yet from a service that published nothing.
export type SettingsPolicy = {
  loaded: boolean;
  rows: PolicyRow[];
  connectors: string[];
  withheld: number;
  note?: string | null;
};

// One voice as Muse lists it: the service's own words, projected per voice.
// Nothing here is a choice the window can act on -- it is read-only.
export type SettingsVoiceRow = {
  id: string;
  name: string;
  description: string;
  gender: string;
  accent: string;
  tone: string;
};

// One suggested voice: the service names an id and a name, nothing more.
export type SettingsVoiceSuggestion = {
  id: string;
  name: string;
};

// The voice the account has now, as the service reports it. `source` reads
// "stored" in an answered read: the strip is the account's own state.
export type SettingsVoiceCurrent = {
  voice_id: string;
  voice_name: string;
  sample_line: string;
  source: string;
};

// The read-only voice inventory. Empty rows with loaded:false mean the app has
// not read the service yet, never that the account has no voices.
export type SettingsVoices = {
  loaded: boolean;
  voices: SettingsVoiceRow[];
  suggested: SettingsVoiceSuggestion[];
  current: SettingsVoiceCurrent | null;
  note: string | null;
};

// One payment method the account's wallet names (`wallet.get`). The service
// nests this list under `result`; the app's own read projects the three fields
// a row needs, so the page never paints a raw wallet payload.
export type BillingMethod = {
  name: string;
  method: string;
  credentials: string[];
};

// The answer to this page's own billing read: the rows and the app's sentence,
// which is the same string the native Settings page prints.
export type BillingAnswer = {
  payment_methods: BillingMethod[];
  sentence: string;
};

// One model provider beside the account's picker: the id a press names, the
// label both surfaces print, whether it needs a key and whether one is held.
// There is no field a key could travel in.
export type ProviderRow = {
  id: string;
  label: string;
  keyed: boolean;
  configured: boolean;
};

// The providers' state as the Models pane reads it: the rows above and the
// provider a turn would use (`null` for the account's own model).
export type ProvidersView = {
  providers: ProviderRow[];
  selected: string | null;
};

// The answer to a providers command: the sheet's whole state again, so one
// press re-paints every row without a second read.
export type ProvidersAnswer = {
  ok: boolean;
  providers: ProvidersView;
};

// The Settings surface as this window opens it: four things the page cannot
// read on its own.
/// One Settings pane's read: the app projects the route to this one line, so
/// the page prints the app's words instead of shaping a payload of its own.
/// The route-less panes' reason travels in the snapshot, not here.
export type SettingsPaneAnswer = {
  ok: boolean;
  line: string;
};

export type SettingsSnapshot = {
  link: SettingsLink;
  updates: SettingsUpdates;
  policy: SettingsPolicy;
  /// The reason a pane with no route in the pinned table gives, word for word
  /// on both surfaces.
  pane_note?: string;
  /// The Freebuff card's explanation: the app words it once, in
  /// `freebuff::CARD_NOTE`, and both surfaces print that string.
  freebuff_note?: string;
  // The two small handoffs' words and address, worded once in the app
  // (handoffs::EXTENSION_TITLE and friends) and carried so the page prints
  // the same strings the command answers with.
  extension_title?: string;
  extension_note?: string;
  extension_url?: string;
  invite_note?: string;
  // Optional only for a fixture that predates the picker: the native payload
  // always carries it, and a snapshot without one paints "not read yet".
  voices?: SettingsVoices;
};

/// The voice pane's read: the whole settings surface plus the one line the
/// pane prints -- the app's own sentence, the same one the native page paints.
export type SettingsVoicesAnswer = SettingsSnapshot & SettingsPaneAnswer;

// One granted folder as the Local host page shows it: the native row's own
// wording, plus the flags behind it.
export type LocalHostGrant = {
  label: string;
  root: string;
  writable: boolean;
  policy: boolean;
  text: string;
};

// One pending approval: the exact operation, path and proposed content the
// native card holds, and the countdown it recomputes on every repaint.
export type LocalHostCard = {
  // The broker's approval id: what Allow once and Deny name, never the path.
  id: string;
  operation: string;
  path: string;
  target?: string | null;
  preview?: string | null;
  deciding: boolean;
  countdown: string;
};

// The Local host page as this window opens it: the controller's read model.
// One filename hit from the local host page's search: the granted folder's
// own label (never its capability id) and the path inside that folder.
export type LocalHostHit = { folder: string; path: string };

// A granted folder the walk could not read, by label and the broker's code.
export type LocalHostRefusal = { folder: string; code: string };

// The app's own answer to a filename search: the query it ran, the hits it
// found, how many names it looked at, and what it could not read.
export type LocalHostSearch = {
  query: string;
  hits: LocalHostHit[];
  refused: LocalHostRefusal[];
  scanned: number;
  truncated: boolean;
};

// One matching line from a content search: the granted folder's label, the
// path inside it, the 1-based line number and the line's own text.
export type LocalHostContentHit = {
  folder: string;
  path: string;
  line: number;
  text: string;
};

// The app's own answer to a content search: the text it looked for, the
// matching lines, the names it scanned, and the folders it could not read.
export type LocalHostContentSearch = {
  query: string;
  hits: LocalHostContentHit[];
  refused: LocalHostRefusal[];
  scanned: number;
  truncated: boolean;
};

export type LocalHostSnapshot = {
  identity: string;
  phase: string;
  notice: string;
  device?: string | null;
  grants: LocalHostGrant[];
  pending: LocalHostCard[];
  log: string[];
  // The filename search over the granted folders: the app's last answer, the
  // one sentence it worded for both windows, and whether a walk is running.
  search_head: string;
  search: LocalHostSearch | null;
  searching: boolean;
  search_summary: string;
  // The content search over the same folders: its last answer, its one
  // sentence, and whether a read is running.
  content_head: string;
  content: LocalHostContentSearch | null;
  searching_content: boolean;
  content_summary: string;
  // The saved write permission and the words for it, as the native page has
  // them: the switch's state and sentence travel as data.
  policy_on: boolean;
  policy_sentence: string;
  approvals_head: string;
  activity_head: string;
};

// One folder in a folder sheet's listing: the name it shows and the path the
// press sends back. Folders only -- the app has no file browser.
export type FolderRow = { name: string; path: string };

// What the app says one folder holds, and where it stands: its own path, the
// parent it can step up to (`null` at the root), and its subfolders.
export type FolderListing = {
  path: string;
  parent?: string | null;
  folders: FolderRow[];
  note?: string | null;
};

// One rail page as the shell lists it: the name the page components answer to
// and the title the native drawer prints.
export type ShellPage = { name: string; title: string };

// One row of the drawer's History: the thread's id, the exact words the native
// sidebar prints for it, and whether it is the open thread.
export type HistoryRow = { id: string; text: string; current: boolean; primary: boolean };

// One row of the Notes listing: the title and the note's first line, as the
// store answered.
export type NoteRow = {
  id: number;
  title: string;
  preview: string;
  updated: string;
  chars: number;
};

// One note as the detail pane shows it.
export type NoteView = {
  id: number;
  title: string;
  body: string;
  updated: string;
};

// The Notes page: the app's own file. There is no host, user or password here
// because notes are local. `selected` and `openError` belong to the detail
// pane, so an empty notebook and a note that could not be read stay apart.
export type NotesSnapshot = {
  rows: NoteRow[];
  loaded: boolean;
  busy: boolean;
  error: string | null;
  selected: NoteView | null;
  opening: boolean;
  openError: string | null;
  armedDelete: number | null;
  sentence: string;
  detailSentence: string;
};

// One entry in the account's activity log, as the app projects it: the
// service's own words, with no field the page does not print.
export type ActivityEntry = {
  timestamp: string;
  type: string;
  title: string;
  status_title: string;
  subtitle: string;
  status: string;
  task_label: string;
};

// One day of the log: its date, the service's own count, and the entries it
// sent. `loaded` separates an unread log from an empty one.
export type ActivityDay = {
  date: string;
  count: number;
  activities: ActivityEntry[];
};

export type ActivitySnapshot = {
  loaded: boolean;
  days: ActivityDay[];
  note: string | null;
};

// One connector Muse's account offers, as Settings -> Connectors lists it.
export type ConnectorRow = {
  id: string;
  name: string;
  description: string;
  management_kind: string;
  state: string;
  needs_reauth: boolean;
  is_custom: boolean;
  supports_multiple_accounts: boolean;
};

// One connector this account registered itself (`custom_connectors.list`).
export type CustomConnector = {
  name: string;
  hosts: string[];
  schema: string;
  mode: string;
  connected: boolean;
  disabled: boolean;
};

// One permission method inside a connector's group.
export type ConnectorMethod = {
  key: string;
  label: string;
  mode: string;
  mode_options: string[];
};

export type ConnectorGroup = { label: string; methods: ConnectorMethod[] };
export type ConnectorSection = { label: string; groups: ConnectorGroup[] };

// What a connect press would open: the service's own action, never a URL the
// page composed.
export type ConnectorAction = { type: string; url: string | null };

// One connector's detail: its own fields, its connect action and the
// permissions the service would ask about.
export type ConnectorDetail = {
  connector: ConnectorRow;
  action: ConnectorAction | null;
  sections: ConnectorSection[];
};

// The Connectors surface as the app holds it: the account's list, the custom
// connectors, and whether either has been read.
export type ConnectorsSnapshot = {
  loaded: boolean;
  connectors: ConnectorRow[];
  custom: CustomConnector[];
  note: string | null;
};

// The shell's own payload: the page list, the account and build stamp the
// native drawer carries, and its History rows. Null History means the app's
// read of the listing failed -- unread, never an empty account. Page data is
// not here: each page asks its own snapshot.
export type ShellSnapshot = {
  pages: ShellPage[];
  account: string;
  build: string;
  history: HistoryRow[] | null;
};

// The sign-in surface as this window opens it: the app's detected interpreter,
// where it would save, the consent the app requires, and its own labels.
export type SigninSnapshot = {
  python: string;
  folder: string;
  consent: boolean;
  status: string;
  error: string;
  browser_open: boolean;
  title: string;
  hint: string;
  consent_sentence: string;
  connect_label: string;
  browser_label: string;
  cancel_label: string;
  choose_label: string;
};

// The first-run step: two lines and whether the app's setup returned. Nothing
// to press, so nothing to write.
export type FirstRunSnapshot = { head: string; sub: string; done: boolean };

// One bundle serves every window: the boot payload names the page it opens.
export type Boot =
  | (LibrarySnapshot & { page?: "library" })
  | (GoalsSnapshot & { page?: "goals" })
  | (TasksSnapshot & { page?: "tasks" })
  | (IdeasSnapshot & { page?: "ideas" })
  | (ThreadsSnapshot & { page?: "threads" })
  | (FeedSnapshot & { page?: "feed" })
  | (SearchSnapshot & { page?: "search" })
  | (MemorySnapshot & { page?: "memory" })
  | (CalendarSnapshot & { page?: "calendar" })
  | (MailSnapshot & { page?: "mail" })
  | (ContactsSnapshot & { page?: "contacts" })
  | (NotesSnapshot & { page?: "notes" })
  | (SettingsSnapshot & { page?: "settings" })
  | (ActivitySnapshot & { page?: "activity" })
  | (ConnectorsSnapshot & { page?: "connectors" })
  | (LocalHostSnapshot & { page?: "localhost" })
  | (ShellSnapshot & { page?: "shell" })
  | (SigninSnapshot & { page?: "signin" })
  | (FirstRunSnapshot & { page?: "firstrun" })
  | (ChatSnapshot & { page?: "chat" });
