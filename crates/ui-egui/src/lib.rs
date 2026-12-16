//! The CADCraft egui front end.
//!
//! A thin shell over [`cadcraft_engine::Session`]: panels read engine state and act through
//! commands (`app.run(id, params)`) or the command line (`app.cmdline(text)`). Nothing here owns
//! drawing data. The layout follows the familiar CAD desktop: title and tool bar, file tabs,
//! Tool Sets on the left, the drawing area with its command line, Layers and Properties on the
//! right, layout tabs and drafting toggles in the status bar.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
#![forbid(unsafe_code)]

pub mod account;
pub mod ai_draft;
pub mod aliasdlg;
pub mod animation;
pub mod appload;
pub mod assistant;
pub mod autohide;
pub mod autosave;
pub mod bedit;
pub mod canvas;
pub mod chrome;
pub mod clipboard;
pub mod closing;
pub mod cloud_save;
pub mod cmdline;
pub mod context_menu;
pub mod control;
pub mod cui;
pub mod cui_icon;
pub mod customize;
pub mod datalinkdlg;
pub mod dialogs;
pub mod dispatch;
pub mod dock_clamp;
pub mod dock_stack;
pub mod docking;
pub mod drop_zone;
pub mod fit;
pub mod focus;
#[cfg(not(target_arch = "wasm32"))]
pub mod fontfolders;
pub mod fontmgr;
#[cfg(not(target_arch = "wasm32"))]
pub mod fontstore;
pub mod fullscreen;
pub mod hatchdlg;
mod mtext_editor;
pub mod notifications;
pub mod pdf_import;
pub mod perfrec;
pub mod prsdlg;
pub mod rtsdlg;
mod sheetapp;
mod sheetcell;
mod sheetlink;
pub mod sheetpaste;
pub mod spacemouse;
pub mod ssdlg;
mod ubotapps;
pub mod vcdlg;
pub mod vddlg;
// The External References palette.
pub mod image_attach;
mod xref_controls;
mod xref_pick;
pub mod xrefs;

pub mod dyngrips;
pub mod dyninput;
pub mod fielddlg;
pub mod folder;
pub mod gpu;
pub mod grip_dyn;
pub mod i18n;
pub mod icons;
pub mod layers;
pub mod linepat;
pub mod lisp_panel;
pub mod lispdlg;
pub mod managers;
pub mod menus;
pub mod opening;
pub mod options;
pub mod palette;
pub mod palettes;
pub mod parametric;
pub mod phone;
pub mod picore;
pub mod plotstyles;
pub mod popup;
pub mod quick;
pub mod quick_access;
pub mod ribbon;
pub mod save_to_file;
pub mod saved_file;
pub mod shortcut_menus;
pub mod shortcuts;
pub mod theme;
pub mod tool_rail;
pub mod toolbars;
pub mod ubplot;
pub mod updates;
pub mod viewcube;
pub mod vpscale;
pub mod wsprofile;

pub mod exchange;

use std::sync::mpsc::Receiver;

use cadcraft_engine::Session;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use control::{ControlRequest, ControlResponse, PendingReply};

/// The host storage key for [`CadApp::prefs_json`].
pub const PREFS_KEY: &str = "cadcraft.prefs";

/// How many recently opened drawings are kept (AutoCAD's default for its file history).
pub const RECENT_FILES: usize = 9;

/// Persisted UI state (serde, so automation can read and set it).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UiState {
    pub docking: docking::Workspace,

    pub interface_language: i18n::Preference,
    pub show_toolsets: bool,
    pub show_palettes: bool,
    pub show_toolbar: bool,
    pub show_file_tabs: bool,
    pub file_tabs_at_top: bool,
    /// Staging rollback switch for deferred view-only tessellation.
    pub coalesce_navigation: bool,
    pub view_history_limit: usize,
    pub show_status_bar: bool,
    pub show_command_line: bool,
    pub show_viewcube: bool,
    pub show_ucs_icon: bool,
    pub show_layer_list: bool,
    /// Keep the system cursor visible over the drawing area (a small crosshair at the centre of the
    /// drawn one) instead of hiding it. Screen magnifiers (Windows Magnifier "follow the mouse
    /// pointer"), screen readers, recorders and remote desktops track the system cursor and lose it
    /// when it is hidden. Off by default; `CADCRAFT_SYSTEM_CURSOR=1` turns it on at startup.
    pub system_cursor: bool,
    /// "Drafting" or "Modeling".
    pub toolset_tab: String,
    pub collapsed_groups: Vec<String>,
    /// Tools the user took out of the Tool Sets palette (command ids); each category's gear
    /// menu puts them back.
    pub hidden_tools: Vec<String>,
    pub properties_all: bool,
    /// Show an in-window menu bar (platforms without a native menu bar, or on request).
    pub in_window_menu: bool,
    pub show_tool_rail: bool,
    pub start_tab: bool,
    pub dialog: Option<String>,
    /// Cloud save failures the user has not dismissed yet ([`cloud_save::show_errors`]).
    pub cloud_save_errors: Vec<String>,
    pub history_lines: usize,
    /// Interface theme: "system" (follow the OS light/dark appearance), "light" or "dark".
    pub theme: theme::ThemePref,
    /// Animation effects (dialog and menu fades, smoothed scrolling): "system" (follow the OS
    /// setting), "on" or "off".
    pub animations: animation::AnimationPref,
    /// The format Save As suggests for a drawing that has no file yet: "dxf" or "dwg".
    pub save_format: SaveFormat,
    /// The version Save and Save As write DWG and DXF files in ("2000" … "2018"), drawings opened
    /// from a file included (Options > Default save version, as AutoCAD's "Save as").
    pub save_version: String,
    /// Drawings opened from a path, newest first (File ▸ Open Recent and the Start page).
    pub recent_files: Vec<String>,
    /// AutoLISP files loaded from a path, newest first (APPLOAD's History).
    pub recent_lisp: Vec<String>,
    /// AutoLISP files (paths) loaded each time the app starts: APPLOAD's Startup Suite. Kept in
    /// the prefs ([`CadApp::prefs_json`]), not in workspaces.
    #[serde(skip)]
    pub lisp_startup: Vec<String>,
    /// Minutes between saves of drawings straight back to their own file (0: off, the default):
    /// Options ▸ Open and Save ([`save_to_file`]). Kept in the prefs, not in workspaces.
    #[serde(skip)]
    pub save_to_file_minutes: u32,
    /// The name pi-core last gave the assistant's agent ([`assistant::name`]): shown after a
    /// restart until pi-core answers again. Kept in the prefs, not in workspaces.
    #[serde(skip)]
    pub picore_agent_name: String,
    /// Drawings (by [`cadcraft_engine::DocState::uid`]) whose last save was a browser download.
    /// Not kept across runs: uids are per run.
    #[serde(skip)]
    pub downloaded: std::collections::BTreeSet<u64>,
    /// Layouts selected together on the layout tabs (Ctrl+click, Shift+click), in tab order;
    /// empty while only the current tab is. Their tab menu deletes or prints them all.
    #[serde(skip)]
    pub layout_selection: Vec<String>,
}

/// A DXF/DWG file version (2000 … 2018).
pub use cadcraft_engine::cmd::file::Version as SaveVersion;

/// The default save format for new drawings, like AutoCAD's Options > Open and Save > "Save as".
/// A drawing opened from a file keeps that file's format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SaveFormat {
    /// CADCraft's native format, and the default.
    #[default]
    Dxf,
    Dwg,
}

impl SaveFormat {
    pub const ALL: [SaveFormat; 2] = [SaveFormat::Dxf, SaveFormat::Dwg];

    /// The file extension, which is also the saved name ("dxf" or "dwg").
    pub fn as_str(self) -> &'static str {
        match self {
            SaveFormat::Dxf => "dxf",
            SaveFormat::Dwg => "dwg",
        }
    }

    pub fn parse(s: &str) -> Option<SaveFormat> {
        SaveFormat::ALL.into_iter().find(|f| f.as_str().eq_ignore_ascii_case(s.trim().trim_start_matches('.')))
    }

    /// The name Save As suggests: a title that already has an extension (a drawing opened from a
    /// file) keeps it; an untitled drawing gets this format's extension.
    pub fn suggested_name(self, title: Option<&str>) -> String {
        match title.map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) if std::path::Path::new(t).extension().is_some() => t.to_owned(),
            Some(t) => format!("{t}.{}", self.as_str()),
            None => format!("Drawing.{}", self.as_str()),
        }
    }
}

impl Default for UiState {
    fn default() -> Self {
        UiState {
            docking: docking::Workspace::default(),

            interface_language: i18n::Preference::default(),
            show_toolsets: true,
            show_palettes: true,
            show_toolbar: true,
            show_file_tabs: true,
            file_tabs_at_top: true,
            coalesce_navigation: true,
            view_history_limit: 50,
            show_status_bar: true,
            show_command_line: true,
            show_viewcube: true,
            show_ucs_icon: true,
            show_layer_list: false,
            system_cursor: std::env::var("CADCRAFT_SYSTEM_CURSOR").is_ok_and(|v| !matches!(v.trim(), "" | "0" | "false" | "off")),
            toolset_tab: "Drafting".into(),
            collapsed_groups: Vec::new(),
            hidden_tools: Vec::new(),
            properties_all: true,
            in_window_menu: !cfg!(target_os = "macos"),
            show_tool_rail: false,
            start_tab: false,
            dialog: None,
            cloud_save_errors: Vec::new(),
            history_lines: 3,
            theme: theme::ThemePref::default(),
            animations: animation::AnimationPref::default(),
            save_format: SaveFormat::default(),
            save_version: SaveVersion::default().year().to_string(),
            recent_files: Vec::new(),
            recent_lisp: Vec::new(),
            lisp_startup: Vec::new(),
            save_to_file_minutes: 0,
            picore_agent_name: String::new(),
            downloaded: std::collections::BTreeSet::new(),
            layout_selection: Vec::new(),
        }
    }
}

/// A kind of non-drawing file that a host dialog filters for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileKind {
    pub label: &'static str,
    pub extensions: &'static [&'static str],
}

/// Host services (file pickers, clipboard) injected by the app so this crate stays portable.
#[derive(Default)]
pub struct Services {
    pub fullscreen: Option<Box<dyn fullscreen::FullscreenHost>>,
    pub pick_open: Option<Box<dyn Fn() -> Option<String>>>,
    pub pick_save: Option<Box<dyn Fn(&str) -> Option<String>>>,
    pub pick_open_kind: Option<Box<dyn Fn(&FileKind) -> Option<String>>>,
    /// Several files of a kind at once (Shift/Ctrl in the host's dialog); `None` where the host
    /// hands picked files over itself (the web).
    pub pick_open_many: Option<Box<dyn Fn(&FileKind) -> Vec<String>>>,
    pub pick_save_kind: Option<Box<dyn Fn(&str, &FileKind) -> Option<String>>>,
    /// Pick a folder (the PDF folder in Options ▸ Open and Save); `None` where folders have no
    /// lasting paths (the web).
    pub pick_folder: Option<Box<dyn Fn() -> Option<String>>>,
    /// Pick the file for xref `name` of drawing `doc` (its uid) where saved paths can't be
    /// followed (the web); the host hands it back through [`CadApp::attach_xref_file`].
    pub pick_xref_file: Option<Box<dyn Fn(u64, &str)>>,
    /// Sign-in and licence status of a host that gates the app; `None` on the web and in tests.
    pub account: Option<std::rc::Rc<dyn account::AccountHost>>,
    pub updates: Option<std::rc::Rc<dyn updates::UpdateHost>>,
    /// Whether the drawing saved as `path` can be saved again without asking anything (the web:
    /// the browser already lets the app write that file). `None`: any drawing with a path can.
    pub saves_in_place: Option<Box<dyn Fn(&str) -> bool>>,
    /// A host is still writing this drawing. Keep it open until the host reports the outcome.
    pub save_pending: Option<Box<dyn Fn(&str) -> bool>>,
    /// The browser's own APPLOAD library (History, LISP folder, Startup Suite); `None` where files
    /// have paths ([`appload`]).
    pub lisp_library: Option<std::rc::Rc<dyn appload::LispLibrary>>,
    /// Live drawing for the user's pi-core assistant; `None` on the web and in builds without it.
    pub picore: Option<std::rc::Rc<dyn picore::PicoreHost>>,
    /// Where diagnostic files the user may choose to send are written (PERFRECORD); `None` on the
    /// web, where the summary is echoed only.
    pub reports_dir: Option<std::path::PathBuf>,
    /// Shows a file in the system's file browser; `None` where there is none.
    pub show_file: Option<Box<dyn Fn(&std::path::Path)>>,
    /// Chat with the user's pi-core assistant (the "Pi Cad" panel); `None` where [`Self::picore`] is.
    pub assistant: Option<std::rc::Rc<dyn assistant::AssistantHost>>,
}

impl Services {
    /// A file of `kind` to open: the host's dialog for that kind, else its drawing dialog. `None` when cancelled.
    pub fn open_file(&self, kind: &FileKind) -> Option<String> {
        match &self.pick_open_kind {
            Some(pick) => pick(&FileKind { label: i18n::t(kind.label), ..*kind }),
            None => self.pick_open.as_ref().and_then(|pick| pick()),
        }
    }

    /// Files of `kind` to open, several at once where the host can; empty when cancelled.
    pub fn open_files(&self, kind: &FileKind) -> Vec<String> {
        match &self.pick_open_many {
            Some(pick) => pick(&FileKind { label: i18n::t(kind.label), ..*kind }),
            None => self.open_file(kind).into_iter().collect(),
        }
    }

    /// Where to save `name` as `kind`, chosen the same way.
    pub fn save_file(&self, name: &str, kind: &FileKind) -> Option<String> {
        match &self.pick_save_kind {
            Some(pick) => pick(name, &FileKind { label: i18n::t(kind.label), ..*kind }),
            None => self.pick_save.as_ref().and_then(|pick| pick(name)),
        }
    }
}

/// How an AI turn stands: still drawing, or ended as pi-core said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiTurnStatus {
    Open,
    Completed,
    Aborted,
    Error,
}

/// Where an [`AiMark`] points.
#[derive(Clone, Debug, PartialEq)]
pub enum AiMarkShape {
    At(cadcraft_geom::Vec2),
    Window(cadcraft_geom::Vec2, cadcraft_geom::Vec2),
    Handles(Vec<cadcraft_engine::doc::Handle>),
}

/// A place the AI marked for the user.
#[derive(Clone, Debug, PartialEq)]
pub struct AiMark {
    pub label: String,
    pub shape: AiMarkShape,
}

/// One pi-core agent turn on one tab (`DocState::uid`), kept until the user keeps or discards it,
/// whatever the user does meanwhile.
#[derive(Clone, Debug)]
pub struct AiTurn {
    pub uid: u64,
    /// The chat the user talks to: the request's `turn`, else its own session.
    pub root: String,
    /// `root` came from the request's `turn`, so pi-core is told when the user discards the turn.
    pub from_turn: bool,
    pub ledger: cadcraft_engine::ai_turn::TurnLedger,
    pub status: AiTurnStatus,
    pub marks: Vec<AiMark>,
    /// "Tô sáng": the canvas highlights what the turn drew.
    pub highlight: bool,
    pub last_edit: std::time::Instant,
    /// Live Draft v1: the turn's writes are a draft a person applies or rejects ([`ai_draft`]).
    pub draft: Option<AiDraft>,
}

impl AiTurn {
    /// A draft that changed something and waits on a person (or on its turn's end).
    pub fn draft_pending(&self) -> bool {
        self.draft.is_some() && !self.ledger.is_empty()
    }
}

/// Live Draft v1: what makes an AI turn a draft (pi-core's `req.draft`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AiDraft {
    /// The root chat's run (`req.draft.turn`), as pi-core names the draft.
    pub turn: String,
    /// The tab's drawing revision ([`CadApp::drawing_revision`]) before the turn's first write.
    pub base_revision: u64,
    /// The `preview_hash` pi-core was last sent in a `draft` frame.
    pub proposed: Option<String>,
    /// AI Draft v2: the changes (model-space handles) the person unchecked in the "Bản nháp AI"
    /// panel; all others are kept by "Áp dụng phần đã chọn".
    pub left_out: std::collections::BTreeSet<cadcraft_engine::doc::Handle>,
}

/// A person's decision about a draft, for the host to tell pi-core (`draft_decided`) and to audit.
#[derive(Clone, Debug, PartialEq)]
pub struct AiDraftDecided {
    pub decision: cadcraft_engine::live_draft::Decision,
    pub by: cadcraft_engine::live_draft::By,
    /// The draft as the person decided it.
    pub report: cadcraft_engine::live_draft::Report,
    /// The `preview_hash` pi-core was last sent, if any: another one is proposed again first.
    pub proposed: Option<String>,
    /// The tab's drawing revision after the decision.
    pub revision: u64,
    /// The drawing's key (`doc.agent.key`), under which its records are kept.
    pub drawing_key: Option<String>,
    /// AI Draft v2: with `Apply`, what reached the drawing when the person applied only part of it.
    pub applied: Option<cadcraft_engine::live_draft::Applied>,
    /// AI Draft v2: the `id` of pi-core's `draft_decide` this decision answers.
    pub id: Option<String>,
}

/// The marks of the latest independent check of one tab; they are not part of any turn.
#[derive(Clone, Debug, PartialEq)]
pub struct AiCheckMarks {
    pub check: String,
    pub marks: Vec<AiMark>,
}

/// Turns kept at once; making one more keeps the oldest.
pub const MAX_AI_TURNS: usize = 8;

/// An AI turn the user discarded, for pi-core to tell the model (device protocol 4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiDiscard {
    /// The chat whose turn it was: the request's `turn`.
    pub session: String,
    /// The tab's `DocState::uid` in decimal.
    pub drawing: String,
    pub objects: usize,
    /// Changes outside model space were not undone.
    pub partial: bool,
}

pub struct CadApp {
    pub system_languages: Vec<String>,
    /// Debug locale is session-only so serializing preferences cannot persist it.
    pub(crate) pseudo_locale: bool,
    /// Whether the operating system shows animations, as the host reads it; `None` when the OS
    /// states nothing or the host cannot ask ([`animation`]).
    pub system_animations: Option<bool>,
    pub session: Session,
    pub ui: UiState,
    /// The interface's own preferences from the Options dialog ([`options`]).
    pub options: options::UiOptions,
    pub services: Services,
    pub job_pump: ubplot::worker::JobPump,
    pub fullscreen: fullscreen::State,
    pub focus: focus::State,
    pub(crate) command_context: egui::Context,
    pub canvas: canvas::CanvasState,
    /// Desktop HID status and navigation preferences; the web host supplies no HID backend.
    /// Fonts the user added and the replacement dialog ([`fontmgr`]).
    pub fontmgr: fontmgr::State,
    pub autohide: autohide::State,
    /// The narrow-screen layout ([`phone`]).
    pub phone: phone::State,
    pub spacemouse: spacemouse::State,
    pub account: account::State,
    pub updates: updates::State,
    pub picore: picore::State,
    /// pi-core agent turns awaiting Keep or Discard, oldest first.
    pub ai_turns: Vec<AiTurn>,
    /// Per tab (`DocState::uid`), the marks of its latest independent check (device protocol 5).
    /// Keep, Discard and new turns leave them; closing the tab drops them.
    pub ai_checks: std::collections::HashMap<u64, AiCheckMarks>,
    /// Discards not yet sent to pi-core; the host empties it each frame.
    pub ai_discards: Vec<AiDiscard>,
    /// Draft decisions not yet sent to pi-core; the host empties it each frame (Live Draft v1).
    pub ai_draft_out: Vec<AiDraftDecided>,
    /// The question about a draft asked before a save or a close ([`ai_draft`]).
    pub(crate) ai_draft_ask: Option<ai_draft::Ask>,
    /// The "Bản nháp AI" panel's view state (AI Draft v2, [`ai_draft::panel`]).
    pub ai_draft_panel: ai_draft::panel::State,
    /// Each tab's drawing revision as pi-core sees it ([`CadApp::drawing_revision`]).
    pub revisions: ai_draft::Revisions,
    /// The "Pi Cad" panel's draft, chat list and other view state ([`assistant::panel`]).
    pub assistant: assistant::panel::State,
    pub cmd: cmdline::CmdLine,
    pub status: Option<(String, f64)>,
    pub notifications: notifications::Center,
    /// The file last written where the user chose, offered to open ([`saved_file`]).
    pub saved: Option<saved_file::Saved>,
    /// Drawings being read on worker threads ([`opening`]).
    pub opening: opening::Opening,
    pub integrated_titlebar: bool,
    /// The app draws the main window's title bar, caption buttons, edges and outline
    /// ([`chrome::window_frame`]); the host sets `enabled` for a window it opened undecorated.
    pub window_frame: chrome::window_frame::State,
    /// A host that frames or scripts the app (an embedding page, `?sample`) sets this so a first run
    /// opens straight into the default workspace instead of the picker.
    pub skip_first_run_picker: bool,
    /// Answers the host gave to drawing saves it took ([`Self::push_host_save`]), oldest first.
    host_saves: std::collections::VecDeque<(u64, Result<(), String>)>,
    /// The host's house workspace preset ([`wsprofile::preferred`]); `None` keeps the picker.
    pub preferred_workspace: Option<&'static str>,
    /// Hide the in-window menu bar in short windows ([`chrome::title_bar::MENU_BAR_MIN_HEIGHT`]).
    pub auto_hide_menu_bar: bool,
    control_rx: Option<Receiver<ControlRequest>>,
    pending_shots: Vec<(u64, Option<String>, std::sync::mpsc::Sender<Value>, f64)>,
    queued_shots: Vec<(u64, f64, u32)>,
    shot_token: u64,
    pub synthetic: Vec<egui::Event>,
    /// Caps the frame rate when presenting without vsync (see [`gpu::FrameCap`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub frame_cap: Option<gpu::FrameCap>,
    /// Language whose interface fonts are installed (`None` until the first frame).
    fonts_language: Option<&'static str>,
    /// The theme last installed into egui (`None` until the first frame).
    shown_theme: Option<egui::Theme>,
    /// Whether the last applied theme was handed to egui as the System preference.
    shown_follows_system: bool,
    /// Whether egui was last told to animate (`None` until the first frame).
    shown_animations: Option<bool>,
    /// The interface scale last handed to egui (`None` until the first frame).
    shown_interface_scale: Option<f32>,
    pub frame_ms: f64,
    pub quit_requested: bool,
    /// The app may close although drawings have unsaved changes (they were dealt with, or the
    /// quit came from the control channel, which never asks).
    pub quit_confirmed: bool,
    /// When [`save_to_file`] next saves (ms); `None` while the option is off.
    pub(crate) save_to_file_due: Option<f64>,
    /// The Startup Suite has been loaded this run ([`appload::startup_tick`]).
    pub(crate) startup_suite_ran: bool,
    /// LISP files waiting for the review question while another file's is open (the Startup
    /// Suite, several files picked or dropped at once): asked one after the other instead of each
    /// load cancelling the question before it (Master V3, APPLOAD).
    pub(crate) lisp_reviews: std::collections::VecDeque<(String, String)>,
    /// PERFRECORD in progress.
    pub(crate) perf_rec: Option<perfrec::Recorder>,
    /// Pending TABLE cell edit, bound to the originating drawing revision.
    pub(crate) sheet_cell: Option<sheetcell::Editor>,
    pub(crate) sheet_return: Option<sheetcell::Return>,
    pub(crate) sheet_paths: std::collections::HashSet<std::path::PathBuf>,
    /// The keyboard shortcuts of a loaded customization file, before any is assigned (V3-CU-02).
    pub(crate) cui_keys: Option<cui::KeysDialog>,
    /// The loaded customization files (name:sha256) whose tool bars are in the profile.
    pub(crate) cui_bars_synced: Vec<String>,
    /// Decoded button images of loaded customization files, by "sha256:image".
    pub(crate) cui_icons: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    /// The names and images loaded files give their buttons, by command id (for the ribbon).
    pub(crate) cui_names: std::sync::Arc<std::collections::HashMap<String, cui::Named>>,
    /// Every graphics adapter wgpu found, as "name (type)", for About and PERFRECORD.
    pub(crate) gpu_adapters: Vec<String>,
    /// A close request waiting for "Save changes?" answers ([`closing`]).
    pub closing: Option<closing::Closing>,
    /// Autosave planner; enabled by the host after its storage is available.
    pub autosave: Option<cadcraft_engine::autosave::Autosaver>,
    pub(crate) browser_autosave: Option<autosave::BrowserAutosave>,
    /// Drawing Recovery: autosave files a crashed app left behind.
    pub recovery: autosave::Recovery,
    /// GPU errors and device loss reported by wgpu ([`gpu::GpuFaults`]).
    pub gpu_faults: std::sync::Arc<gpu::GpuFaults>,
    /// The notice shown after one (see [`autosave::gpu_notice`]).
    pub gpu_notice: Option<autosave::GpuNotice>,
    /// The Command Aliases dialog while open ([`aliasdlg`]).
    pub alias_dlg: Option<aliasdlg::AliasDlgState>,
    /// The Hatch and Gradient dialog while open or picking ([`hatchdlg`]).
    pub hatch_dlg: Option<hatchdlg::HatchDlgState>,
    /// The RTS form is hidden while a command it started runs ([`rtsdlg`]).
    pub rts_picking: bool,
    /// The VC form is hidden while its scan of STORY lines runs ([`vcdlg`]).
    pub vc_scanning: bool,
    /// The PRS windows ([`prsdlg`]).
    pub prs: prsdlg::Windows,
    /// SS's dialog, while schedule rows wait for it ([`ssdlg`]).
    pub ss: ssdlg::Form,
    /// The VD form's tab and its cross beam window ([`vddlg`]).
    pub vd: vddlg::State,
    /// The hatch the open Hatch dialog would make, drawn under it, with the settings it is for.
    pub(crate) hatch_preview: Option<(serde_json::Value, Vec<cadcraft_doc::Entity>)>,
    /// The Edit Block Definition dialog ([`bedit`]).
    pub bedit: bedit::State,
    /// The linetype and hatch pattern forms, and the patterns kept for the next start.
    pub linepat: linepat::State,
    /// Workspace profile layers, layout undo and their storage ([`wsprofile`]).
    pub ws: wsprofile::WsState,
    pub customize: customize::State,
    pub palette: palette::State,
}

impl CadApp {
    pub fn new(session: Session, services: Services) -> Self {
        CadApp {
            system_languages: Vec::new(),
            pseudo_locale: false,
            system_animations: None,
            session,
            ui: UiState::default(),
            options: options::UiOptions::default(),
            services,
            job_pump: ubplot::worker::JobPump::default(),
            fullscreen: fullscreen::State::default(),
            focus: focus::State::default(),
            command_context: egui::Context::default(),
            canvas: canvas::CanvasState::default(),
            fontmgr: fontmgr::State::default(),
            autohide: autohide::State::default(),
            phone: phone::State::default(),
            spacemouse: spacemouse::State::default(),
            account: account::State::default(),
            updates: updates::State::default(),
            picore: picore::State::default(),
            ai_turns: Vec::new(),
            ai_checks: std::collections::HashMap::new(),
            ai_discards: Vec::new(),
            ai_draft_out: Vec::new(),
            ai_draft_ask: None,
            ai_draft_panel: ai_draft::panel::State::default(),
            revisions: ai_draft::Revisions::default(),
            assistant: assistant::panel::State::default(),
            cmd: cmdline::CmdLine::default(),
            status: None,
            notifications: notifications::Center::default(),
            saved: None,
            opening: opening::Opening::default(),
            integrated_titlebar: false,
            window_frame: chrome::window_frame::State::default(),
            skip_first_run_picker: false,
            host_saves: std::collections::VecDeque::new(),
            preferred_workspace: None,
            auto_hide_menu_bar: false,
            control_rx: None,
            pending_shots: Vec::new(),
            queued_shots: Vec::new(),
            shot_token: 0,
            synthetic: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            frame_cap: None,
            fonts_language: None,
            shown_theme: None,
            shown_follows_system: false,
            shown_animations: None,
            shown_interface_scale: None,
            frame_ms: 0.0,
            quit_requested: false,
            quit_confirmed: false,
            save_to_file_due: None,
            startup_suite_ran: false,
            lisp_reviews: Default::default(),
            perf_rec: None,
            sheet_cell: None,
            sheet_return: None,
            sheet_paths: Default::default(),
            cui_keys: None,
            cui_bars_synced: Vec::new(),
            cui_icons: std::collections::HashMap::new(),
            cui_names: std::sync::Arc::default(),
            gpu_adapters: Vec::new(),
            closing: None,
            autosave: None,
            browser_autosave: None,
            recovery: autosave::Recovery::default(),
            gpu_faults: std::sync::Arc::default(),
            gpu_notice: None,
            alias_dlg: None,
            hatch_dlg: None,
            rts_picking: false,
            vc_scanning: false,
            prs: prsdlg::Windows::default(),
            ss: ssdlg::Form::default(),
            vd: vddlg::State::default(),
            hatch_preview: None,
            bedit: bedit::State::default(),
            linepat: linepat::State::default(),
            ws: wsprofile::WsState::default(),
            customize: customize::State::default(),
            palette: palette::State::default(),
        }
    }

    /// The interface language shown: the chosen one, or English when this computer has no font
    /// for it (Chinese or Korean without a suitable font would be boxes).
    pub fn language(&self) -> &'static str {
        if self.pseudo_locale {
            return "qps";
        }
        let l = self.ui.interface_language.resolve(&self.system_languages);
        if theme::can_show(l) { l } else { "en" }
    }

    /// Draw the canvas on the GPU with the app's wgpu render state (eframe's
    /// `CreationContext::wgpu_render_state`). Without it the canvas draws on the CPU. `stencil`:
    /// the format of the render pass's stencil buffer when the app asked for one (eframe
    /// `NativeOptions::stencil_buffer`); clipped viewports are clipped with it.
    pub fn set_wgpu(&mut self, rs: &egui_wgpu::RenderState, stencil: Option<egui_wgpu::wgpu::TextureFormat>) {
        self.canvas.gpu_target = Some(gpu::install(rs, &self.gpu_faults, stencil));
        self.canvas.gpu_device = Some(rs.device.clone());
        self.apply_renderer();
        let info = rs.adapter.get_info();
        log::info!(
            "graphics adapter: {} ({:?}, {:?}, vendor {:#06x} device {:#06x}, driver {} {})",
            info.name,
            info.backend,
            info.device_type,
            info.vendor,
            info.device,
            info.driver,
            info.driver_info
        );
        self.canvas.gpu_adapter = Some(format!("{} ({}, {})", info.name, info.backend, gpu::kind_name(info.device_type)));
        // A laptop with two graphics cards (Dell G3: Intel UHD + GeForce GTX 1650) where Windows
        // hands UbotCAD the integrated one: zoom and pan lag although the faster card is there
        // (Master V3, V3-PF-07). UbotCAD asks for the high-performance card; a per-app Windows
        // setting can still override that, and only the user can change it.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let all: Vec<(String, egui_wgpu::wgpu::DeviceType)> =
                rs.available_adapters.iter().map(|a| a.get_info()).map(|i| (i.name, i.device_type)).collect();
            log::info!("graphics adapters available: {all:?}");
            self.gpu_adapters = all.iter().map(|(name, kind)| format!("{name} ({})", gpu::kind_name(*kind))).collect();
            if let Some(discrete) = gpu::faster_card_unused(info.device_type, &all) {
                log::warn!("graphics: drawing with the integrated {} while {discrete} is available", info.name);
                self.set_status(crate::tf!(
                    "UbotCAD draws with {used} although this computer also has {discrete}. For smoother zoom and pan, set UbotCAD to \"High performance\" in Windows Settings > System > Display > Graphics, then restart it.",
                    used = info.name,
                    discrete = discrete
                ));
            }
        }
        // Microsoft's software rasterizer: no graphics card driver could be used.
        if info.device_type == egui_wgpu::wgpu::DeviceType::Cpu {
            log::warn!("graphics: drawing in software ({}), expect lag", info.name);
            self.set_status(crate::tl!(
                "No graphics card driver could be used: UbotCAD draws in software and runs slowly. Update the graphics card driver."
            ));
        }
    }

    /// The name a plot or PDF save dialog suggests for `name`: inside the PDF folder (Options ▸
    /// Open and Save, `plotFolder`) when one is set, so the dialog opens there. The web has no
    /// folders, so the name stays as it is there.
    pub fn plot_file_name(&self, name: &str) -> String {
        let dir = self.options.plot_folder.trim();
        if dir.is_empty() || cfg!(target_arch = "wasm32") {
            return name.to_string();
        }
        std::path::Path::new(dir).join(name).to_string_lossy().into_owned()
    }

    /// Draw the canvas on the GPU when the app runs on wgpu, Hardware acceleration is on (Options
    /// ▸ System) and the GPU has not failed this session; on the CPU otherwise. A driver that
    /// draws nothing without reporting it (UBOT CAD góp ý 09/11 #2: new objects vanished but their
    /// grips showed) is worked around by turning the option off.
    pub fn apply_renderer(&mut self) {
        let on = self.options.hardware_acceleration && !self.canvas.gpu_failed;
        self.canvas.gpu = self.canvas.gpu_target.filter(|_| on);
    }

    pub fn with_control(mut self, rx: Receiver<ControlRequest>) -> Self {
        self.control_rx = Some(rx);
        self
    }

    /// The open turn of `root` on tab `uid`, made from the tab as it is now when there is none.
    /// Making one keeps an ended turn of the same tab and chat, and the oldest beyond
    /// [`MAX_AI_TURNS`].
    pub fn ai_turn_mut(&mut self, uid: u64, root: &str) -> &mut AiTurn {
        let same = |turn: &AiTurn| turn.uid == uid && turn.root == root;
        if let Some(at) = self.ai_turns.iter().position(|turn| same(turn) && turn.status == AiTurnStatus::Open) {
            return &mut self.ai_turns[at];
        }
        // A draft waiting on a person is never dropped for a newer turn: only the person decides it.
        self.ai_turns.retain(|turn| !same(turn) || turn.draft_pending());
        let mut excess = (self.ai_turns.len() + 1).saturating_sub(MAX_AI_TURNS);
        self.ai_turns.retain(|turn| {
            let gone = excess > 0 && !turn.draft_pending();
            excess -= usize::from(gone);
            !gone
        });
        let (base, depth) = match self.session.docs.iter().find(|doc| doc.uid == uid) {
            Some(doc) => (doc.doc.clone(), doc.undo.len()),
            // The tab is gone: the turn goes with the next `observe`.
            None => (std::sync::Arc::new(cadcraft_doc::Drawing::default()), 0),
        };
        let at = self.ai_turns.len();
        self.ai_turns.push(AiTurn {
            uid,
            root: root.to_owned(),
            from_turn: false,
            ledger: cadcraft_engine::ai_turn::TurnLedger::new(base, depth),
            status: AiTurnStatus::Open,
            marks: Vec::new(),
            highlight: true,
            last_edit: std::time::Instant::now(),
            draft: None,
        });
        &mut self.ai_turns[at]
    }

    /// Keep: the turn's work stays and its card and highlight go. A draft is applied.
    pub fn ai_turn_keep(&mut self, index: usize) {
        if self.ai_turns.get(index).is_some_and(|turn| turn.draft.is_some()) {
            if let Err(error) = self.ai_draft_decide(index, cadcraft_engine::live_draft::Decision::Apply, cadcraft_engine::live_draft::By::App) {
                self.set_status(crate::i18n::echo(&error).into_owned());
            }
            return;
        }
        if index < self.ai_turns.len() {
            self.ai_turns.remove(index);
        }
    }

    /// Discard: take the turn back (one step the user can undo) and queue the notice to pi-core. A
    /// draft is rejected instead: pi-core hears `draft_decided`, not `discarded`.
    pub fn ai_turn_discard(&mut self, index: usize) -> Result<cadcraft_engine::ai_turn::DiscardReport, String> {
        if self.ai_turns.get(index).is_some_and(|turn| turn.draft.is_some()) {
            let (_, report) =
                self.ai_draft_decide_with(index, cadcraft_engine::live_draft::Decision::Reject, cadcraft_engine::live_draft::By::App)?;
            return report.ok_or_else(|| cadcraft_engine::EngineError::NoDocument.to_string());
        }
        let turn = self.ai_turns.get(index).ok_or_else(|| cadcraft_engine::EngineError::NoDocument.to_string())?;
        let report = self.session.ai_turn_discard(turn.uid, &turn.ledger).map_err(|error| error.to_string())?;
        let turn = self.ai_turns.remove(index);
        if turn.from_turn {
            self.ai_discards.push(AiDiscard { session: turn.root, drawing: turn.uid.to_string(), objects: report.objects, partial: report.partial });
        }
        Ok(report)
    }

    /// Run a command programmatically (or a UI command).
    pub fn run(&mut self, id: &str, params: Value) -> Result<Value, String> {
        self.dispatch(id, params).result
    }

    /// Options > Default save version for the engine: Save and Save As write DWG and DXF files in
    /// it, as AutoCAD's "Save as" format (a drawing opened from an older or newer file included).
    pub(crate) fn sync_save_version(&mut self) {
        self.session.save_version = SaveVersion::parse(&self.ui.save_version);
    }

    /// Start a command as if typed (interactive when it has prompts).
    pub fn start(&mut self, name: &str) {
        self.sync_save_version();
        if let Some(result) = menus::run_ui_command(self, name, &Value::Null) {
            if name.starts_with(cui::RUN_COMMAND)
                && let Err(message) = result
            {
                self.session.echo(message);
            }
            return;
        }
        let aliases = cadcraft_engine::cmd::file::pgp::aliases();
        if let Err(e) = self.session.start(name) {
            self.session.echo(e.to_string());
        }
        if let Err(error) = wsprofile::sync_aliases(self, &aliases) {
            self.session.echo(error);
        }
    }

    /// Submit a line of command-line text. A refused line is echoed to the history; the error is
    /// also returned.
    pub fn cmdline(&mut self, text: &str) -> Option<String> {
        let recovered = self.vietnamese_typing(text);
        let text = recovered.as_deref().unwrap_or(text);
        if !self.session.prompting() {
            let first = text.split_whitespace().next().unwrap_or("");
            // `cmd {json}` is a programmatic call: the engine runs it with those parameters.
            let json_form = text.trim_start().get(first.len()..).is_some_and(|rest| rest.trim_start().starts_with('{'));
            let jobs_command = cadcraft_engine::cmd::registry::resolve_command(first) == Some("ubplot.jobs");
            if json_form && (menus::is_ui_command(&first.to_ascii_lowercase()) || jobs_command) {
                let result = serde_json::from_str::<Value>(text.trim_start().get(first.len()..).unwrap_or(""))
                    .map_err(|error| error.to_string())
                    .and_then(|params| self.run(&first.to_ascii_lowercase(), params));
                if jobs_command
                    && let Ok(value) = &result
                    && !value.is_null()
                {
                    self.session.echo(value.to_string());
                }
                if let Err(error) = result {
                    self.session.echo(error.clone());
                    return Some(error);
                }
                return None;
            }
            if jobs_command && text.split_whitespace().count() == 1 {
                self.start("ui.ubplot.jobs");
                return None;
            }
            // Typed OSNAP opens Drafting Settings, as in AutoCAD; F3 and the status bar still toggle.
            // A typed alias (built-in or the user's own) reaches the same dialog as its command.
            let typed = first.to_ascii_lowercase();
            let resolved = cadcraft_engine::cmd::resolve_alias(&typed);
            let ui_id = if resolved == "osnap" { "dsettings" } else { typed.as_str() };
            // -PURGE, -LAYER…: the dashed forms keep their command-line prompts.
            let resolved = if typed.starts_with('-') { typed.clone() } else { resolved };
            // APPLOAD and NETLOAD typed with a path load it; alone they open their dialog or picker.
            let typed_path = matches!(resolved.as_str(), "appload" | "netload" | "cuiload" | "menuload") && text.split_whitespace().nth(1).is_some();
            // A routine's (defun c:H …) comes before the alias H (AutoCAD reads acad.pgp aliases
            // last), not before a command's own name: the engine runs it, so the alias's dialog
            // (HATCH) must not open instead.
            // A loaded LPC .NET command (NETLOAD) comes before both; RTS opens its form.
            let net = (!typed.starts_with('-') && cadcraft_engine::find_command(&typed).is_none())
                .then(|| cadcraft_engine::cmd::netlpc::find(&self.session, &typed).map(|c| c.id))
                .flatten();
            let lisp_over_alias = !typed.starts_with(['_', '.', '-'])
                && cadcraft_engine::find_command(&typed).is_none()
                && (self.session.lisp_defines_command(&typed) || net.is_some());
            if !first.is_empty()
                && !json_form
                && !typed_path
                && let Some(result) = match net {
                    Some(id) => menus::run_ui_command(self, &format!("netlpc.{id}"), &Value::Null),
                    None if lisp_over_alias => None,
                    None => menus::run_ui_command(self, ui_id, &Value::Null)
                        .or_else(|| (resolved != typed).then(|| menus::run_ui_command(self, &resolved, &Value::Null)).flatten()),
                }
            {
                if let Err(error) = result {
                    self.session.echo(error.clone());
                    return Some(error);
                }
                return None;
            }
        }
        let aliases = cadcraft_engine::cmd::file::pgp::aliases();
        let result = self.session.cmdline(text).map_err(|error| error.to_string());
        let sync = wsprofile::sync_aliases(self, &aliases);
        let e = result.and(sync).err()?;
        self.session.echo(e.clone());
        Some(e)
    }

    /// The line with its first word restored when Vietnamese typing (Unikey, EVKey) rewrote a
    /// command name or keyword (`MỈROR` for MIRROR, `Yé` for Yes; Master V3 V3-IN-09). Free text
    /// (TEXT contents, names) is never touched. `None`: nothing to restore.
    fn vietnamese_typing(&mut self, text: &str) -> Option<String> {
        let first = text.split_whitespace().next()?;
        if first.is_ascii() {
            return None;
        }
        let names: Vec<String> = match self.session.current_prompt() {
            Some(p) if p.takes_spaces() => return None,
            Some(p) => p.keywords.iter().map(|k| k.to_ascii_lowercase()).collect(),
            None if self.session.prompting() => return None,
            None => {
                let mut names: Vec<String> = Vec::new();
                for spec in cadcraft_engine::cmd::command_specs() {
                    names.push(spec.id.to_ascii_lowercase());
                    names.extend(spec.aliases.iter().map(|a| a.to_ascii_lowercase()));
                }
                names.extend(cadcraft_engine::cmd::file::pgp::aliases().into_iter().map(|(alias, _)| alias.to_ascii_lowercase()));
                names.extend(menus::UI_COMMANDS.iter().map(|c| c.0).filter(|id| !id.contains('.')).map(str::to_string));
                names
            }
        };
        let found = cadcraft_engine::telex::recover(first, names.iter().map(String::as_str));
        match found.as_slice() {
            [] => None,
            [name] => {
                let name = name.to_ascii_uppercase();
                self.session.echo(crate::tf!(
                    "{typed} was read as {name}: Vietnamese typing (Unikey, EVKey) changed what was typed.",
                    typed = first,
                    name = name
                ));
                let at = text.find(first).unwrap_or(0);
                Some(format!("{}{}{}", text.get(..at).unwrap_or(""), name, text.get(at + first.len()..).unwrap_or("")))
            }
            several => {
                let list = several.iter().map(|n| n.to_ascii_uppercase()).collect::<Vec<_>>().join(", ");
                self.session.echo(crate::tf!(
                    "{typed} may be {names}: Vietnamese typing (Unikey, EVKey) changed what was typed. Turn it off or type the command again.",
                    typed = first,
                    names = list
                ));
                None
            }
        }
    }

    /// The theme the interface shows now (the choice resolved against the OS appearance).
    pub fn shown_theme(&self) -> egui::Theme {
        self.shown_theme.unwrap_or_else(|| self.ui.theme.resolve(None))
    }

    /// Whether the interface shows animation effects now (the choice resolved against the OS
    /// setting).
    pub fn shows_animations(&self) -> bool {
        self.ui.animations.resolve(self.system_animations)
    }

    /// Preferences kept across restarts, as JSON for the host's storage ([`PREFS_KEY`]).
    pub fn prefs_json(&self) -> String {
        let mut prefs = json!({
            "theme": self.ui.theme.as_str(),
            "animations": self.ui.animations.as_str(),
            "interfaceLanguage": self.ui.interface_language.code(),
            "saveFormat": self.ui.save_format.as_str(),
            "saveVersion": self.ui.save_version,
            "fileTabsAtTop": self.ui.file_tabs_at_top,
            "coalesceNavigation": self.ui.coalesce_navigation,
            "viewHistoryLimit": self.ui.view_history_limit,
        });
        if self.spacemouse.settings != spacemouse::Settings::default() {
            prefs["spacemouse"] = json!(self.spacemouse.settings);
        }
        if !self.ui.recent_files.is_empty() {
            prefs["recentFiles"] = json!(self.ui.recent_files);
        }
        if !self.ui.recent_lisp.is_empty() {
            prefs["recentLisp"] = json!(self.ui.recent_lisp);
        }
        if !self.ui.lisp_startup.is_empty() {
            prefs["startupLisp"] = json!(self.ui.lisp_startup);
        }
        if self.ui.save_to_file_minutes > 0 {
            prefs["saveToFileMinutes"] = json!(self.ui.save_to_file_minutes);
        }
        if !self.ui.picore_agent_name.is_empty() {
            prefs["picoreAgentName"] = json!(self.ui.picore_agent_name);
        }
        if self.session.sheet_paste != cadcraft_engine::cmd::clipboard::rich::PastePrefs::default() {
            prefs["sheetPaste"] = json!(self.session.sheet_paste);
        }
        let patterns = linepat::saved_text(self);
        if !patterns.is_empty() {
            prefs["userPatterns"] = json!(patterns);
        }
        // Customization files loaded with CUILOAD load again with UbotCAD, as AutoCAD keeps partial
        // menus loaded (files with a path: not those the browser handed over).
        let cui: Vec<&str> = self.session.cui.groups.iter().map(|g| g.path.as_str()).filter(|p| std::path::Path::new(p).is_absolute()).collect();
        if !cui.is_empty() {
            prefs["cuiFiles"] = json!(cui);
        }
        // SAYHELLO (LPC's StructuralApps): loads again with UbotCAD, as AutoCAD keeps it registered.
        if cadcraft_engine::cmd::netlpc::setup::registered(&self.session) {
            prefs["structuralApps"] = json!(true);
        }
        prefs.to_string()
    }

    /// Restore preferences saved by [`Self::prefs_json`]; unknown or malformed values are ignored.
    pub fn load_prefs(&mut self, json: &str) {
        let Ok(v) = serde_json::from_str::<Value>(json) else { return };
        if let Some(prefs) = v.get("spacemouse") {
            let _ = self.spacemouse.load_settings(prefs);
        }
        if let Some(p) = v.get("sheetPaste").and_then(|p| serde_json::from_value::<cadcraft_engine::cmd::clipboard::rich::PastePrefs>(p.clone()).ok())
        {
            self.session.sheet_paste = p;
        }
        if let Some(t) = v.get("theme").and_then(Value::as_str).and_then(theme::ThemePref::parse) {
            self.ui.theme = t;
        }
        if let Some(a) = v.get("animations").and_then(Value::as_str).and_then(animation::AnimationPref::parse) {
            self.ui.animations = a;
        }
        if let Some(on) = v.get("fileTabsAtTop").and_then(Value::as_bool) {
            self.ui.file_tabs_at_top = on;
        }
        if let Some(on) = v.get("coalesceNavigation").and_then(Value::as_bool) {
            self.ui.coalesce_navigation = on;
        }
        if let Some(n) = v.get("viewHistoryLimit").and_then(Value::as_u64).filter(|n| (1..=100).contains(n)) {
            self.ui.view_history_limit = n as usize;
        }
        if let Some(l) = v.get("interfaceLanguage").and_then(Value::as_str).and_then(i18n::Preference::parse) {
            self.ui.interface_language = l;
        }
        if let Some(f) = v.get("saveFormat").and_then(Value::as_str).and_then(SaveFormat::parse) {
            self.ui.save_format = f;
        }
        if let Some(v) = v.get("saveVersion").and_then(Value::as_str).and_then(SaveVersion::parse) {
            self.ui.save_version = v.year().to_string();
        }
        if let Some(files) = v.get("recentFiles").and_then(Value::as_array) {
            self.ui.recent_files = files.iter().filter_map(Value::as_str).filter(|p| !p.is_empty()).take(RECENT_FILES).map(str::to_string).collect();
        }
        if let Some(files) = v.get("recentLisp").and_then(Value::as_array) {
            self.ui.recent_lisp =
                files.iter().filter_map(Value::as_str).filter(|p| !p.is_empty()).take(appload::RECENT_LISP).map(str::to_string).collect();
        }
        if let Some(files) = v.get("startupLisp").and_then(Value::as_array) {
            self.ui.lisp_startup =
                files.iter().filter_map(Value::as_str).filter(|p| !p.is_empty()).take(appload::RECENT_LISP).map(str::to_string).collect();
        }
        if let Some(n) = v.get("saveToFileMinutes").and_then(Value::as_u64).filter(|n| *n <= u64::from(save_to_file::MAX_MINUTES)) {
            self.ui.save_to_file_minutes = n as u32;
        }
        if let Some(text) = v.get("userPatterns").and_then(Value::as_str) {
            linepat::restore(self, text);
        }
        if let Some(name) = v.get("picoreAgentName").and_then(Value::as_str).map(str::trim).filter(|name| !name.is_empty()) {
            self.ui.picore_agent_name = name.to_string();
        }
        if v.get("structuralApps").and_then(Value::as_bool) == Some(true) {
            cadcraft_engine::cmd::netlpc::setup::restore(&mut self.session);
        }
        if let Some(files) = v.get("cuiFiles").and_then(Value::as_array) {
            for path in files.iter().filter_map(Value::as_str).take(cadcraft_engine::cmd::cui::MAX_GROUPS) {
                if let Err(e) = self.session.execute("cuiload", &json!({ "path": path })) {
                    self.session.echo(e.to_string());
                }
            }
        }
    }

    pub fn set_status(&mut self, s: impl Into<String>) {
        let message = s.into();
        self.notifications.push(&message);
        self.status = Some((message, now_ms()));
    }

    /// Open the drawing at `path`. Natively the file is read on a worker thread while an
    /// "Opening ..." card shows ([`opening`]); [`Self::finish_opening`] adds it when ready. On the
    /// web it opens at once.
    pub fn open_path(&mut self, path: &str) {
        // A picture (dropped on the window): placed with IMAGEATTACH.
        if image_attach::is_image_name(path) {
            return self.attach_image_path(path);
        }
        // A PDF (dropped on the window): one of its pages comes in with PDFIMPORT (PIH V06: it said
        // "unsupported file type pdf").
        if pdf_import::is_pdf_name(path) {
            return pdf_import::import_path(self, path);
        }
        // A customization file (dropped on the window): loaded as CUILOAD loads it.
        if cui::is_cui_file(path) {
            return cui::load_path(self, path);
        }
        // A LISP or DCL file (dropped on the window): loaded as APPLOAD loads it.
        if is_lisp_file(path) || is_dcl_file(path) {
            match cadcraft_engine::lisp::builtins::read_source_file(path) {
                Some(text) => {
                    // APPLOAD's History: the file can be loaded again with one click.
                    let recent = &mut self.ui.recent_lisp;
                    recent.retain(|p| p != path);
                    recent.insert(0, path.to_string());
                    recent.truncate(appload::RECENT_LISP);
                    self.load_lisp(path, &text);
                }
                None => self.open_failed(crate::tf!("APPLOAD: can't read {path}", path = path)),
            }
            return;
        }
        // Already open (góp ý 16/11 mục 11): its tab comes to the front, as AutoCAD does, instead of
        // a second copy whose edits would overwrite the first's.
        if let Some(i) = self.session.docs.iter().position(|d| d.path.as_deref().is_some_and(|p| opening::same_file(p, path))) {
            let _ = self.run("document.switch", json!({ "index": i }));
            self.ui.start_tab = false;
            self.set_status(crate::tf!("{path} is already open; switched to it.", path = path));
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Being read already (opened twice quickly): one copy only.
            if self.opening.reading(path) {
                return;
            }
            self.opening.start(path);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let r = self.run("open", json!({ "path": path }));
            self.opened(r);
        }
    }

    /// Add the files whose background read has finished; report the ones that failed as a failed
    /// OPEN is reported. Called every frame.
    pub fn finish_opening(&mut self) {
        for (_, outcome) in self.opening.poll() {
            let r = match outcome {
                Ok(f) => self.session.finish_open(f).map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            if let Err(e) = &r {
                self.session.echo(e.clone());
            }
            self.opened(r);
        }
    }

    /// Load a LISP file: its routine runs and may wait for the user (APPLOAD typed or from the
    /// menu runs this way too).
    fn load_lisp(&mut self, name: &str, text: &str) {
        // A review question is open: this file waits its turn rather than cancelling it.
        if self.session.lisp_review_pending() {
            if self.lisp_reviews.len() < appload::MAX_QUEUED_REVIEWS {
                self.lisp_reviews.push_back((name.to_string(), text.to_string()));
            } else {
                self.session.echo(crate::tf!("APPLOAD: {name} was not loaded: too many files are waiting for review", name = name));
            }
            return;
        }
        if let Err(e) = self.session.lisp_load_interactive(name, text) {
            self.session.echo(e.to_string());
        }
    }

    /// The largest file [`Self::open_bytes`] opens. A drawing opened from its contents (the
    /// browser, where files have no path) is held in memory several times over while it is decoded,
    /// so it is capped below the DWG reader's own limit instead of running out of memory.
    pub const MAX_OPEN_BYTES: u64 = 256 << 20;

    /// The largest DWG [`Self::open_bytes`] opens. Reading one peaks at about 40 times its size
    /// (an 86 MB DWG at 3.3 GB), and past wasm32's 4 GB the browser tab crashes.
    pub const MAX_OPEN_DWG_BYTES: u64 = 90 << 20;

    /// Why a `len`-byte file called `name` is too large for [`Self::open_bytes`], if it is. A DWG
    /// is recognised by its name here; [`Self::open_bytes`] also looks at the contents.
    pub fn open_size_error(name: &str, len: u64) -> Option<String> {
        Self::size_error(name, len, is_dwg_name(name))
    }

    fn size_error(name: &str, len: u64, dwg: bool) -> Option<String> {
        let mb = len as f64 / 1048576.0;
        if dwg && len > Self::MAX_OPEN_DWG_BYTES {
            return Some(crate::tf!(
                "Open: {name} is {mb} MB; the browser opens DWG files up to {max} MB. Open it in the desktop app.",
                name = name,
                mb = format!("{mb:.1}"),
                max = Self::MAX_OPEN_DWG_BYTES >> 20
            ));
        }
        (len > Self::MAX_OPEN_BYTES).then(|| {
            crate::tf!(
                "Open: {name} is {mb} MB, larger than the {max} MB UbotCAD opens in the browser",
                name = name,
                mb = format!("{mb:.1}"),
                max = Self::MAX_OPEN_BYTES >> 20
            )
        })
    }

    /// Open a drawing from its contents where there is no path to open (on the web: the file
    /// picker, a dropped file). Runs OPEN with `{data, name}` as [`Self::open_path`] runs it with
    /// `{path}`; failures show on the command line and in the status bar.
    pub fn open_bytes(&mut self, name: &str, bytes: &[u8]) {
        if image_attach::is_image_name(name) {
            return self.attach_image_bytes(name, bytes.to_vec());
        }
        if let Some(e) = Self::size_error(name, bytes.len() as u64, is_dwg_name(name) || is_dwg_content(bytes)) {
            return self.open_failed(e);
        }
        if is_lisp_file(name) || is_dcl_file(name) {
            return self.load_lisp(name, &cadcraft_engine::lisp::source_text(name, bytes));
        }
        // Read directly rather than through OPEN {data}: its base64 copy of a large DWG can push
        // the web build past wasm32's 4 GB.
        let r = cadcraft_engine::cmd::file::read_data(bytes, name).and_then(|f| self.session.finish_open(f).map_err(|e| e.to_string()));
        if let Err(e) = &r {
            self.session.echo(e.clone());
        }
        self.opened(r);
    }

    /// Report a file that could not be opened before OPEN ran (unreadable, too large) as a failed
    /// OPEN is reported: on the command line and in the status bar.
    pub fn open_failed(&mut self, e: impl Into<String>) {
        let e = e.into();
        self.session.echo(e.clone());
        self.set_status(e);
    }

    /// Queue the host's answer to the drawing save it took under `id`.
    pub fn push_host_save(&mut self, id: u64, result: Result<(), String>) {
        self.host_saves.push_back((id, result));
    }

    /// The host's answers queued since the last call.
    pub fn take_host_saves(&mut self) -> Vec<(u64, Result<(), String>)> {
        self.host_saves.drain(..).collect()
    }

    fn opened(&mut self, r: Result<Value, String>) {
        match r {
            Err(e) => self.set_status(e),
            Ok(v) => {
                self.ui.start_tab = false;
                self.canvas.zoom_pending = true;
                let doc = v.get("index").and_then(Value::as_u64).and_then(|i| self.session.docs.get(usize::try_from(i).ok()?));
                if let Some(path) = doc.and_then(|d| d.path.clone()) {
                    self.remember_recent(path);
                }
                // A partial read (DWG records left out) shows in the status bar too, not only on
                // the command line.
                if let Some(w) = v.get("warnings").and_then(Value::as_array).and_then(|w| w.first()).and_then(Value::as_str) {
                    self.set_status(w.to_string());
                }
                // A drawing can finish opening outside the frame's language scope (a background
                // read polled before drawing): these notes are worded in the user's language.
                let language = self.language();
                i18n::with_language(language, || {
                    self.notify_missing_fonts();
                    xref_pick::hint_missing(self);
                });
                // A dynamic block's own drawing: ask whether to open it in the Block Editor.
                if self.session.state().is_ok_and(|st| cadcraft_engine::blockedit::has_authoring_elements(&st.doc)) {
                    self.ui.dialog = Some("authoring".into());
                }
            }
        }
    }

    /// Put `path` first in File ▸ Open Recent and on the Start page.
    fn remember_recent(&mut self, path: String) {
        let recent = &mut self.ui.recent_files;
        recent.retain(|p| *p != path);
        recent.insert(0, path);
        recent.truncate(RECENT_FILES);
    }

    /// Per-frame logic before layout.
    pub fn logic(&mut self, ctx: &egui::Context) {
        if self.command_context != *ctx && self.services.fullscreen.is_none() && self.fullscreen.phase == fullscreen::Phase::Requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        }
        self.command_context = ctx.clone();
        fullscreen::sync(self, ctx);
        account::poll(self);
        updates::poll(self);
        sheetcell::on_return(self, ctx);
        // A long LISP routine runs a slice per frame, so the window stays live (and Esc stops it).
        self.session.lisp_tick();
        if self.session.lisp_busy() {
            ctx.request_repaint();
        }
        // Closing the window (title bar, File ▸ Exit, Cmd+Q) with unsaved changes asks first.
        if ctx.input(|i| i.viewport().close_requested()) && self.request_quit() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        chrome::window_frame::logic(self, ctx);
        let language = self.language();
        if self.fonts_language != Some(language) {
            theme::install_fonts(ctx, language);
            self.fonts_language = Some(language);
        }
        // Resolved every frame, so a System choice follows the OS appearance live (winit and the
        // browser report changes as input); the saved choice itself never changes here.
        let shown = self.ui.theme.resolve(ctx.system_theme());
        theme::set_active(shown);
        theme::set_canvas(self.options.canvas());
        let follows_system = self.ui.theme == theme::ThemePref::System;
        if self.shown_theme != Some(shown) || self.shown_follows_system != follows_system {
            theme::apply(ctx, shown, follows_system);
            self.shown_theme = Some(shown);
            self.shown_follows_system = follows_system;
        }
        theme::apply_density(ctx, self.ws.effective.layout.density);
        // Resolved every frame too, so a System choice follows the OS setting live.
        let animate = self.shows_animations();
        if self.shown_animations != Some(animate) {
            animation::apply(ctx, animate);
            self.shown_animations = Some(animate);
        }
        if !animate {
            animation::unsmooth_scroll(ctx);
        }
        // Applied only when the saved scale changes, so egui's own keyboard zoom keeps working
        // within a session (and is never saved).
        let scale = self.options.interface_scale;
        if self.shown_interface_scale != Some(scale) {
            ctx.set_zoom_factor(scale);
            self.shown_interface_scale = Some(scale);
        }
        self.drain_control(ctx);
        self.finish_opening();
        self.opening.show(ctx);
        if !self.synthetic.is_empty() {
            ctx.request_repaint();
        }
        self.collect_screenshots(ctx);
        self.issue_screenshots(ctx);
        self.gpu_fault_tick(ctx);
        managers::plot_window_resume(self, ctx);
        ubplot::resume(self, ctx);
        ubplot::worker::tick(self, ctx);
        hatchdlg::resume(self);
        rtsdlg::resume(self);
        vcdlg::resume(self);
        vddlg::resume(self);
        prsdlg::resume(self);
        fielddlg::resume(self, ctx);
        self.autosave_tick(ctx);
        save_to_file::tick(self, ctx);
        appload::startup_tick(self);
        wsprofile::apply::sync_scale(self, ctx);
        wsprofile::apply::remap_screen(self, ctx);
        wsprofile::tick(self, ctx);
        menus::shortcuts(self, ctx);
        #[cfg(not(target_arch = "wasm32"))]
        assistant::panel::take_drops(self, ctx);
        #[cfg(not(target_arch = "wasm32"))]
        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            let p = f.path().to_string_lossy().to_string();
            if !p.is_empty() {
                self.open_path(&p);
            }
        }
    }

    /// Wait for the frame cap (if any), then inject synthetic events (one pointer event per frame).
    pub fn raw_input_hook(&mut self, raw: &mut egui::RawInput) {
        // Before the synthetic events, so a scripted click is never taken for a window resize.
        chrome::window_frame::input_hook(self, raw);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(cap) = &mut self.frame_cap {
            cap.wait();
        }
        if self.synthetic.is_empty() {
            return;
        }
        let n = match self.synthetic.first() {
            Some(egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. }) => 1,
            _ => self.synthetic.iter().position(|e| matches!(e, egui::Event::Key { pressed: false, .. })).map_or(self.synthetic.len(), |i| i + 1),
        };
        if let Some(egui::Event::PointerMoved(p) | egui::Event::PointerButton { pos: p, .. }) = self.synthetic.first() {
            raw.events.push(egui::Event::PointerMoved(*p));
        }
        // A synthetic click holds its Shift/Ctrl (Shift+click a grip); the next move lets go.
        match self.synthetic.first() {
            Some(egui::Event::PointerButton { modifiers, .. }) => raw.events.push(egui::Event::ModifiersChanged(*modifiers)),
            Some(egui::Event::PointerMoved(_)) => raw.events.push(egui::Event::ModifiersChanged(egui::Modifiers::default())),
            _ => {}
        }
        let n = n.min(self.synthetic.len());
        raw.events.extend(self.synthetic.drain(..n));
    }

    /// Lay out the whole window.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        i18n::with_language(self.language(), || self.draw(ui));
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        for doc in &mut self.session.docs {
            doc.view_history.set_limit(self.ui.view_history_limit);
        }
        self.sync_save_version();
        self.command_context = ui.ctx().clone();
        let t0 = now_ms();
        control::begin_frame(ui.ctx());
        assistant::name::refresh(self);
        phone::begin_frame(self, ui.ctx());
        let phone = self.phone.active;
        let t = theme::Tokens::get();
        if !focus::hides(self, focus::Chrome::Toolbars) {
            chrome::title_and_toolbar(self, ui);
        }
        if self.ui.file_tabs_at_top && self.ui.show_file_tabs && !focus::hides(self, focus::Chrome::FileTabs) {
            egui::Panel::top("cc_file_tabs")
                .exact_size(chrome::file_tabs_height(self.ws.effective.layout.density))
                .frame(egui::Frame::NONE)
                .show(ui, |ui| chrome::file_tabs(self, ui));
        }
        if self.ui.in_window_menu && !focus::hides(self, focus::Chrome::MenuBar) && !chrome::title_bar::menu_bar_hidden(self, ui.ctx()) {
            menus::menu_bar(self, ui);
        }
        chrome::quick_access(self, ui, quick_access::QuickAccessRow::OwnRowAboveRibbon);
        if !focus::hides(self, focus::Chrome::Ribbon) {
            ribbon::render::show(self, ui);
        }
        chrome::quick_access(self, ui, quick_access::QuickAccessRow::OwnRowBelowRibbon);
        if self.ui.show_status_bar && !focus::hides(self, focus::Chrome::StatusBar) {
            chrome::status_bar(self, ui);
        }
        if !focus::hides(self, focus::Chrome::Toolbars) {
            toolbars::show_docked(ui, self, wsprofile::schema::Dock::Bottom);
        }
        if !phone && !focus::hides(self, focus::Chrome::Toolbars) {
            toolbars::show_docked(ui, self, wsprofile::schema::Dock::Left);
            toolbars::show_docked(ui, self, wsprofile::schema::Dock::Right);
        }
        let has_doc = !self.session.docs.is_empty() && !self.ui.start_tab;
        if !has_doc && (self.focus.active() || self.fullscreen.phase != fullscreen::Phase::Off) {
            cmdline::keyboard(self, ui.ctx());
        }
        if has_doc && !phone && self.ui.show_tool_rail && !focus::hides(self, focus::Chrome::Panels) {
            tool_rail::show(self, ui);
        }
        if has_doc && self.ui.show_command_line && !self.focus.active() {
            cmdline::show_docked(self, ui);
        }
        if has_doc && !phone && !focus::hides(self, focus::Chrome::Panels) {
            autohide::edges(self, ui);
        }
        if has_doc && !phone && !self.ui.show_toolsets && !focus::hides(self, focus::Chrome::Panels) {
            palettes::toolsets_strip(self, ui);
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(t.canvas)).show(ui, |ui| {
            if has_doc {
                if focus::hides(self, focus::Chrome::Panels) {
                    canvas::show(self, ui);
                } else if phone {
                    phone::canvas(self, ui);
                } else {
                    docking::show(self, ui);
                }
            } else {
                if !self.ui.file_tabs_at_top && self.ui.show_file_tabs && !focus::hides(self, focus::Chrome::FileTabs) {
                    chrome::file_tabs(self, ui);
                }
                chrome::start_page(self, ui);
            }
        });
        if has_doc && !phone && !focus::hides(self, focus::Chrome::Panels) {
            autohide::overlay(self, ui.ctx());
        }
        if has_doc && phone && !focus::hides(self, focus::Chrome::Panels) {
            phone::sheet(self, ui.ctx());
        }
        if !focus::hides(self, focus::Chrome::Toolbars) {
            toolbars::show_floating(ui.ctx(), self);
        }
        focus::exit_button(ui.ctx(), self);
        dialogs::show(self, ui.ctx());
        ubplot::jobs_panel::show(self, ui.ctx());
        wsprofile::conflict::show_conflict_dialog(ui.ctx(), self);
        palettes::patterns::prompt_picker(self, ui.ctx());
        ai_draft::ask_window(self, ui.ctx());
        closing::prompt(self, ui.ctx());
        appload::review_prompt(self, ui.ctx());
        cui::keys_dialog(self, ui.ctx());
        cui::sync_toolbars(self, ui.ctx());
        autosave::show(self, ui.ctx());
        autosave::gpu_notice(self, ui.ctx());
        saved_file::show(self, ui.ctx());
        drop_zone::show(self, ui.ctx());
        chrome::window_frame::overlay(self, ui.ctx());
        self.frame_ms = now_ms() - t0;
        self.perf_frame(ui.ctx());
    }

    fn drain_control(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.control_rx.take() else { return };
        while let Ok(req) = rx.try_recv() {
            // Timed out while queued: the client was told it did not run (#345).
            if !req.begin() {
                continue;
            }
            let reply = req.reply.clone();
            match control::handle(self, ctx, &req) {
                control::Outcome::Done(v) => {
                    let _ = reply.send(v);
                }
                control::Outcome::Screenshot { path } => {
                    self.shot_token += 1;
                    let token = self.shot_token;
                    self.queued_shots.push((token, now_ms() + 120.0, 0));
                    self.pending_shots.push((token, path, reply, now_ms() + 8000.0));
                }
                control::Outcome::Render(job) => job.spawn(move |result| {
                    let _ = reply.send(control::render_response(result));
                }),
            }
            ctx.request_repaint();
        }
        self.control_rx = Some(rx);
    }

    fn issue_screenshots(&mut self, ctx: &egui::Context) {
        let now = now_ms();
        // Wait for a background rebuild for the current view, so the shot shows the drawing at
        // that view, but not past the reply's deadline.
        let building = self.canvas.building();
        self.queued_shots.retain_mut(|(token, at, frames)| {
            *frames += 1;
            if now >= *at && *frames >= 3 && (!building || now >= *at + SHOT_REBUILD_WAIT_MS) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(*token)));
                false
            } else {
                true
            }
        });
        if !self.queued_shots.is_empty() || !self.pending_shots.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    fn collect_screenshots(&mut self, ctx: &egui::Context) {
        if self.pending_shots.is_empty() {
            return;
        }
        let events: Vec<_> = ctx.input(|i| {
            i.raw
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Screenshot { user_data, image, .. } => {
                        let token = user_data.data.as_ref().and_then(|d| d.downcast_ref::<u64>()).copied()?;
                        Some((token, image.clone()))
                    }
                    _ => None,
                })
                .collect()
        });
        for (token, image) in events {
            if let Some(i) = self.pending_shots.iter().position(|(t, ..)| *t == token) {
                let (_, path, reply, _) = self.pending_shots.remove(i);
                let _ = reply.send(control::save_screenshot(&image, path.as_deref()));
            }
        }
        let now = now_ms();
        self.pending_shots.retain(|(_, _, reply, deadline)| {
            if now < *deadline {
                return true;
            }
            let _ = reply.send(json!({"ok": false, "error": "no frame was presented (screen locked or window hidden); use ui.render"}));
            false
        });
    }
}

/// How long a control-channel screenshot waits for a background rebuild before it is taken
/// anyway (the reply itself times out after 8 s).
const SHOT_REBUILD_WAIT_MS: f64 = 6000.0;

pub fn now_ms() -> f64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
    }
    #[cfg(target_arch = "wasm32")]
    {
        0.0
    }
}

/// AutoLISP source, picked by Load Application where files have no path (the browser).
/// The other AutoCAD application files are listed too, so APPLOAD can say why they don't load.
pub const LISP_FILE: FileKind = FileKind {
    label: "AutoCAD Apps (LSP, DCL, VLX, FAS, DVB, ARX, DLL)",
    extensions: &["lsp", "dcl", "vlx", "fas", "dvb", "arx", "crx", "dbx", "dll"],
};

/// NETLOAD's picker: .NET assemblies (the LPC apps built in).
pub const NET_ASSEMBLY_FILE: FileKind = FileKind { label: ".NET Assemblies (DLL)", extensions: &["dll"] };
/// PRS: an ETABS results export (XML; an Access .mdb is refused with a message).
pub const ETABS_FILE: FileKind = FileKind { label: "Access/XML Database", extensions: &["xml", "mdb", "accdb"] };

/// A template or drawing whose layouts LAYOUT Template copies in.
pub const LAYOUT_TEMPLATE_FILE: FileKind = FileKind { label: "Drawing templates (DWT, DWG, DXF)", extensions: &["dwt", "dwg", "dxf"] };

/// A plot style table: AutoCAD's `.ctb`/`.stb` or our own JSON, imported by the Plot Style Manager.
pub const PLOT_STYLE_FILE: FileKind = FileKind { label: "Plot style tables (CTB, STB)", extensions: &["ctb", "stb", "json"] };

/// A linetype definition file, loaded by the Linetype Manager.
pub const LINETYPE_FILE: FileKind = FileKind { label: "Linetype definitions (LIN)", extensions: &["lin"] };

/// A hatch pattern file, loaded by the Hatch dialog.
pub const PATTERN_FILE: FileKind = FileKind { label: "Hatch patterns (PAT)", extensions: &["pat"] };

/// A LISP file APPLOAD loads, by its name: source (`.lsp`) or compiled (`.vlx`, `.fas`).
pub fn is_lisp_file(name: &str) -> bool {
    std::path::Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| ["lsp", "vlx", "fas"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// A DCL dialog file by name: APPLOAD keeps it for the routines that call `load_dialog`.
pub fn is_dcl_file(name: &str) -> bool {
    cadcraft_engine::lisp::dcl::is_dcl_name(name)
}

/// A DWG or DWG template by name.
fn is_dwg_name(name: &str) -> bool {
    std::path::Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case("dwg") || e.eq_ignore_ascii_case("dwt"))
}

/// DWG contents whatever the name: the `AC10xx` magic `cadcraft_dwg::is_dwg` checks (this crate
/// doesn't depend on the DWG bridge).
fn is_dwg_content(bytes: &[u8]) -> bool {
    bytes.len() > 6 && bytes.starts_with(b"AC10") && bytes.get(4..6).is_some_and(|v| v.iter().all(u8::is_ascii_digit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use theme::{ThemePref, Tokens};

    fn app() -> CadApp {
        CadApp::new(Session::empty(), Services::default())
    }

    /// One frame of `logic` with the OS reporting `system` as its appearance.
    fn frame(app: &mut CadApp, ctx: &egui::Context, system: Option<egui::Theme>) {
        let raw = egui::RawInput { system_theme: system, ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| app.logic(ui.ctx()));
        out.textures_delta.clear();
    }

    #[test]
    fn theme_choice_persists_and_drives_tokens() {
        let mut a = app();
        assert_eq!(a.ui.theme, ThemePref::Dark, "default keeps today's look");
        assert!(a.run("ui.theme", json!({ "theme": "Purple" })).is_err());
        assert_eq!(a.run("ui.theme", json!({ "theme": "light" })).ok(), Some(json!({ "theme": "light", "shown": "light" })));
        // Saved and restored by the host.
        let mut b = app();
        b.load_prefs(&a.prefs_json());
        assert_eq!(b.ui.theme, ThemePref::Light);
        b.load_prefs("not json");
        b.load_prefs(r#"{"theme": "sepia"}"#);
        assert_eq!(b.ui.theme, ThemePref::Light, "bad prefs are ignored");
        // A fixed choice ignores the OS; the tokens and egui follow the choice.
        let ctx = egui::Context::default();
        frame(&mut b, &ctx, Some(egui::Theme::Dark));
        assert_eq!(Tokens::get(), Tokens::LIGHT);
        assert_eq!(ctx.theme(), egui::Theme::Light);
        // The menu items reach the same setting; so does `ui.set` (the UiState JSON).
        b.start("ui.theme.dark");
        frame(&mut b, &ctx, Some(egui::Theme::Light));
        assert_eq!(Tokens::get(), Tokens::DARK);
        assert_eq!(ctx.theme(), egui::Theme::Dark);
        let ui: UiState = serde_json::from_value(json!({ "theme": "system" })).unwrap_or_default();
        assert_eq!(ui.theme, ThemePref::System);
    }

    #[test]
    fn system_theme_follows_the_os_live_and_stays_saved_as_system() {
        let mut a = app();
        a.start("ui.theme.system");
        let ctx = egui::Context::default();
        frame(&mut a, &ctx, Some(egui::Theme::Light));
        assert_eq!(Tokens::get(), Tokens::LIGHT);
        assert_eq!(ctx.theme(), egui::Theme::Light);
        frame(&mut a, &ctx, Some(egui::Theme::Dark));
        assert_eq!(Tokens::get(), Tokens::DARK);
        assert_eq!(ctx.theme(), egui::Theme::Dark);
        frame(&mut a, &ctx, None);
        assert_eq!(Tokens::get(), Tokens::of(theme::SYSTEM_FALLBACK), "no OS appearance: the documented fallback");
        assert_eq!(a.ui.theme, ThemePref::System);
        let prefs: Value = serde_json::from_str(&a.prefs_json()).unwrap();
        assert_eq!(prefs["theme"], "system");
    }

    #[test]
    fn system_theme_keeps_egui_on_the_system_preference() {
        let mut a = app();
        a.start("ui.theme.system");
        let ctx = egui::Context::default();
        frame(&mut a, &ctx, Some(egui::Theme::Light));
        // A concrete Light would pin the native window appearance and hide later OS changes.
        assert_eq!(ctx.options(|o| o.theme_preference), egui::ThemePreference::System);
        a.start("ui.theme.dark");
        frame(&mut a, &ctx, Some(egui::Theme::Light));
        assert_eq!(ctx.options(|o| o.theme_preference), egui::ThemePreference::Dark);
        a.start("ui.theme.system");
        frame(&mut a, &ctx, Some(egui::Theme::Light));
        assert_eq!(ctx.options(|o| o.theme_preference), egui::ThemePreference::System);
    }

    #[test]
    fn default_save_format_persists_and_names_new_drawings() {
        let mut a = app();
        assert_eq!(a.ui.save_format, SaveFormat::Dxf, "default keeps DXF, CADCraft's native format");
        assert!(a.run("ui.saveformat", json!({ "format": "pdf" })).is_err());
        assert_eq!(a.run("ui.saveformat", json!({ "format": "DWG" })).ok(), Some(json!({ "saveFormat": "dwg" })));
        assert_eq!(a.run("ui.saveformat", json!({})).ok(), Some(json!({ "saveFormat": "dwg" })), "no format: report it");
        // Saved and restored by the host; bad values are ignored.
        let mut b = app();
        b.load_prefs(&a.prefs_json());
        assert_eq!(b.ui.save_format, SaveFormat::Dwg);
        b.load_prefs(r#"{"saveFormat": "svg"}"#);
        assert_eq!(b.ui.save_format, SaveFormat::Dwg);
        // The menu items reach the same setting, and resetting the palettes keeps it.
        b.start("ui.saveformat.dxf");
        assert_eq!(b.ui.save_format, SaveFormat::Dxf);
        b.start("ui.saveformat.dwg");
        b.start("ui.resetpalettes");
        assert_eq!(b.ui.save_format, SaveFormat::Dwg);
        // Untitled drawings get the format's extension; files keep their own.
        assert_eq!(SaveFormat::Dwg.suggested_name(Some("Drawing1")), "Drawing1.dwg");
        assert_eq!(SaveFormat::Dxf.suggested_name(Some("Drawing1")), "Drawing1.dxf");
        assert_eq!(SaveFormat::Dwg.suggested_name(Some("Floorplan.dxf")), "Floorplan.dxf");
        assert_eq!(SaveFormat::Dxf.suggested_name(Some("Floorplan.DWG")), "Floorplan.DWG");
        assert_eq!(SaveFormat::Dwg.suggested_name(None), "Drawing.dwg");
        assert_eq!(SaveFormat::Dwg.suggested_name(Some("  ")), "Drawing.dwg");
        let ui: UiState = serde_json::from_value(json!({ "saveFormat": "dwg" })).unwrap_or_default();
        assert_eq!(ui.save_format, SaveFormat::Dwg);
    }
}
