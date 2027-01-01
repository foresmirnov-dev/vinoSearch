//! The search window: `vinosearch-settings --search "query"`, opened
//! from KRunner's Show all results and GNOME Shell's provider icon. Every file
//! a query finds, photos and media as grids of thumbnails and text, documents,
//! code and sessions as a list with their snippet, narrowed by kind, folder,
//! date and file type.
//!
//! A window of its own rather than a settings page: it opens per query and wants the room a grid
//! needs. It shares the settings' theme, header and accessibility helpers, and asks the runner over
//! D-Bus; it never loads the model.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use vino_ui::a11y;
use vino_ui::eframe::egui::{
    self, Align, Color32, FontId, Key, Layout, Modifiers, RichText, Sense,
};
use vino_ui::file_tile::{self, Format};
use vino_ui::icons::{self, Icon};
use vino_ui::logo;
use vino_ui::theme;
use vino_ui::widgets::{self, Button, MenuItem};

use super::tilde;
use vinosearch_shared::config::Formats;

mod examples;
mod past;
mod selection;
mod source;
mod thumbs;

use past::Past;
use selection::Selection;
use source::{Ask, Found, Kind, Link, Source, TypedFilter, file_name};
use thumbs::{Thumb, Thumbs};

const TITLE: &str = "vinoSearch";
/// As KRunner's plugin and GNOME Shell's provider: fewer letters say too little.
const MIN_QUERY_CHARS: usize = 3;
const TYPING_PAUSE: f64 = 0.4;
/// Results left on screen this long, in seconds, were searched for: what was
/// typed on the way to them wasn't.
const STANDS: f64 = 2.5;
const PAST_ROW: f32 = 40.0;
const TILE: f32 = 150.0;
const TILE_LABEL: f32 = 24.0;
const SELECTED_TILE_EDGE: f32 = 4.0;
const TILE_RADIUS: f32 = theme::shape::MEDIUM;
const GRID_TILE: f32 = 60.0;
const DAY: i64 = 86_400;
/// Room for a recorded session's five actions and some of its path on one line
/// (pinned by `window::search::ui_tests::every_action_fits_whatever_the_width`).
const ACTIONS_BESIDE_PATH: f32 = 720.0;
/// Opening more files than this at once asks first.
const OPENS_WITHOUT_ASKING: usize = 10;
const MENU_WIDTH: f32 = 180.0;
const MENU_MIN: f32 = 140.0;
const MENU_ICON: f32 = 16.0 + 6.0;
const HEADER_INSET: f32 = 20.0;
/// Files whose contents aren't indexed, as a section and a filter.
const BY_NAME: &str = "Other files";
/// Sections shown as grids: a video's thumbnail is its picture.
const GRIDS: [(&str, [Kind; 1]); 2] = [("Images", [Kind::Image]), ("Media", [Kind::Media])];
/// Sections shown as lists, under the grids.
const LISTS: [(&str, &[Kind]); 2] = [
    (
        "Text and documents",
        &[Kind::Text, Kind::Document, Kind::Code, Kind::Session],
    ),
    (BY_NAME, &[Kind::Name]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Modified {
    Any,
    Day,
    Week,
    Month,
    Year,
}

impl Modified {
    const ALL: [Modified; 5] = [
        Modified::Any,
        Modified::Day,
        Modified::Week,
        Modified::Month,
        Modified::Year,
    ];

    fn label(self) -> &'static str {
        match self {
            Modified::Any => "Any time",
            Modified::Day => "Past day",
            Modified::Week => "Past week",
            Modified::Month => "Past month",
            Modified::Year => "Past year",
        }
    }

    fn since(self, now: i64) -> i64 {
        now - match self {
            Modified::Any => return i64::MIN,
            Modified::Day => DAY,
            Modified::Week => 7 * DAY,
            Modified::Month => 30 * DAY,
            Modified::Year => 365 * DAY,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Filters {
    text: bool,
    documents: bool,
    images: bool,
    code: bool,
    sessions: bool,
    media: bool,
    names: bool,
    folder: Option<String>,
    modified: Modified,
    extension: Option<String>,
}

impl Default for Filters {
    fn default() -> Self {
        Filters {
            text: true,
            documents: true,
            images: true,
            code: true,
            sessions: true,
            media: true,
            names: true,
            folder: None,
            modified: Modified::Any,
            extension: None,
        }
    }
}

impl Filters {
    fn keeps(&self, f: &Found, now: i64) -> bool {
        let kind = match f.kind {
            Kind::Text => self.text,
            Kind::Document => self.documents,
            Kind::Image => self.images,
            Kind::Code => self.code,
            Kind::Session => self.sessions,
            Kind::Media => self.media,
            Kind::Name => self.names,
        };
        kind && self
            .folder
            .as_ref()
            .is_none_or(|root| Path::new(&f.path).starts_with(root))
            && f.mtime >= self.modified.since(now)
            && self.extension.as_ref().is_none_or(|e| *e == f.extension())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Open,
    OpenTranscript,
    OpenFolder,
    Copy,
    FindSimilar,
}

/// The file the results are like, in place of a query.
struct Like {
    path: String,
    /// The search it was found by, to go back to; empty for none.
    back: String,
}

impl Like {
    fn name(&self) -> &str {
        file_name(&self.path)
    }
}

/// What the window opens with.
pub enum Start<'a> {
    Query(&'a str),
    Similar(&'a str),
}

/// A query and the filters it was made with.
type Made = (String, Filters);

pub struct SearchWindow {
    query: String,
    searched: String,
    like: Option<Like>,
    typed_at: Option<f64>,
    /// Numbers each search, so an answer to an older one is dropped.
    asked: u64,
    searching: bool,
    results: Vec<Found>,
    /// Those read from the query, unlike `filters`.
    typed_filters: Vec<TypedFilter>,
    /// As `Answer::only_kind`.
    only_kind: String,
    /// The search on screen and since when, until it is remembered.
    standing: Option<(Made, f64)>,
    remembered: Option<Made>,
    past: Vec<Past>,
    all_past: bool,
    error: Option<String>,
    filters: Filters,
    selection: Selection,
    /// The paths shown, in the order they are drawn.
    order: Vec<String>,
    /// Files to open once that is confirmed.
    to_open: Option<Vec<Found>>,
    focus_lead: bool,
    notice: Option<(widgets::Tone, String)>,
    link: Link,
    thumbs: Thumbs,
    focus_query: bool,
    caret_to_end: bool,
    focus_first: bool,
    now: fn() -> i64,
    /// The file types that are on, for the examples.
    formats: Formats,
    focused: bool,
    kde_header: Option<theme::KdeHeader>,
    app_title_bar: bool,
    text_scale: f32,
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl SearchWindow {
    fn with(query: &str, source: impl Source) -> Self {
        let mut window = SearchWindow {
            query: query.trim().to_owned(),
            searched: String::new(),
            like: None,
            typed_at: None,
            asked: 0,
            searching: false,
            results: Vec::new(),
            typed_filters: Vec::new(),
            only_kind: String::new(),
            standing: None,
            remembered: None,
            past: Vec::new(),
            all_past: false,
            error: None,
            filters: Filters::default(),
            selection: Selection::default(),
            order: Vec::new(),
            to_open: None,
            focus_lead: false,
            notice: None,
            link: Link::start(source),
            thumbs: Thumbs::default(),
            focus_query: true,
            caret_to_end: false,
            focus_first: false,
            now: unix_now,
            formats: Formats::default(),
            focused: true,
            kde_header: theme::kde_header(),
            app_title_bar: false,
            text_scale: 1.0,
        };
        if !window.query.is_empty() {
            window.search();
        }
        window
    }

    fn search(&mut self) {
        self.typed_at = None;
        let query = self.query.trim().to_owned();
        if query == self.searched && (self.searching || self.error.is_none()) {
            return;
        }
        self.asked += 1;
        self.searched = query.clone();
        self.like = None;
        self.searching = true;
        self.link.send(Ask::Search(self.asked, query));
    }

    /// Shows the files like the one at `path` in place of the search on screen.
    fn find_similar(&mut self, path: String) {
        let searched = std::mem::take(&mut self.searched);
        let back = self.like.take().map_or(searched, |like| like.back);
        self.fill(String::new());
        self.typed_at = None;
        self.typed_filters.clear();
        self.selection.clear();
        self.asked += 1;
        self.searching = true;
        self.link.send(Ask::Similar(self.asked, path.clone()));
        self.like = Some(Like { path, back });
    }

    fn retry(&mut self) {
        match &self.like {
            Some(like) => self.find_similar(like.path.clone()),
            None => self.search(),
        }
    }

    fn nothing_asked(&self) -> bool {
        self.searched.is_empty() && self.like.is_none()
    }

    /// Runs `query` as if it had been typed, or empties the window for none.
    fn search_for(&mut self, query: String) {
        self.fill(query);
        if self.query.is_empty() {
            self.forget_the_search();
        } else {
            self.search();
        }
    }

    /// Back to an empty window. An answer still on its way is dropped.
    fn forget_the_search(&mut self) {
        self.asked += 1;
        self.searched.clear();
        self.like = None;
        self.typed_at = None;
        self.searching = false;
        self.results.clear();
        self.typed_filters.clear();
        self.error = None;
        self.selection.clear();
    }

    /// Puts `query` in the box as if it had been typed, to type on from.
    fn fill(&mut self, query: String) {
        self.query = query;
        self.focus_query = true;
        self.caret_to_end = true;
    }

    fn made(&self) -> Made {
        (self.searched.clone(), self.filters.clone())
    }

    fn remember(&mut self) {
        if self.searched.is_empty() {
            return;
        }
        let made = self.made();
        if self.remembered.as_ref() != Some(&made) {
            self.link
                .send(Ask::Remember(made.0.clone(), made.1.to_text()));
            self.remembered = Some(made);
        }
    }

    /// Search as you type has no submit, so a search counts once its results
    /// have stood a while, or one is acted on (pinned by
    /// `window::search::ui_tests::a_search_is_remembered_once_it_stands_or_is_used`).
    fn remember_once_it_stands(&mut self, ctx: &egui::Context) {
        let settled = !self.searching
            && !self.searched.is_empty()
            && !self.results.is_empty()
            && self.query.trim() == self.searched
            && self.remembered.as_ref() != Some(&self.made());
        if !settled {
            self.standing = None;
            return;
        }
        let now = ctx.input(|i| i.time);
        let made = self.made();
        let since = match &self.standing {
            Some((standing, since)) if *standing == made => *since,
            _ => {
                self.standing = Some((made, now));
                now
            }
        };
        let left = STANDS - (now - since);
        if left > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        } else {
            self.remember();
        }
    }

    fn is_saved(&self) -> bool {
        self.past
            .iter()
            .any(|s| s.saved && s.query == self.searched && s.filters == self.filters)
    }

    fn save_or_unsave(&mut self) {
        let (query, filters) = self.made();
        self.link.send(if self.is_saved() {
            Ask::Unsave(query)
        } else {
            Ask::Save(query, filters.to_text())
        });
    }

    /// Opens or copies `files`. The other actions are for one file.
    fn act(&mut self, act: Act, files: &[Found]) {
        let [f, ..] = files else {
            return;
        };
        self.remember();
        self.link.send(match act {
            Act::Open if files.len() > OPENS_WITHOUT_ASKING => {
                self.to_open = Some(files.to_vec());
                return;
            }
            Act::Open => return self.open(files),
            Act::OpenTranscript => Ask::Open(f.path.clone(), 0),
            Act::OpenFolder => Ask::OpenFolder(f.path.clone()),
            Act::Copy => Ask::Copy(files.iter().map(|f| f.path.clone()).collect()),
            Act::FindSimilar => return self.find_similar(f.path.clone()),
        });
    }

    fn open(&self, files: &[Found]) {
        for f in files {
            self.link.send(if f.timed() {
                Ask::Play(f.path.clone(), f.at)
            } else {
                Ask::Open(f.path.clone(), f.at)
            });
        }
    }

    /// The selected files, in the order they are drawn.
    fn chosen(&self) -> Vec<Found> {
        self.order
            .iter()
            .filter(|path| self.selection.has(path))
            .filter_map(|path| self.results.iter().find(|f| &f.path == path))
            .cloned()
            .collect()
    }

    /// The selected files if `f` is one of them, otherwise `f`.
    fn chosen_with(&self, f: &Found) -> Vec<Found> {
        if self.selection.has(&f.path) {
            self.chosen()
        } else {
            vec![f.clone()]
        }
    }

    fn shown(&self) -> Vec<Found> {
        let now = (self.now)();
        self.results
            .iter()
            .filter(|f| self.filters.keeps(f, now))
            .cloned()
            .collect()
    }

    fn follow_what_is_shown(&mut self, shown: &[Found]) {
        let mut drawn: Vec<&Found> = shown.iter().collect();
        drawn.sort_by_key(|f| {
            let grid = GRIDS.iter().position(|(_, kinds)| kinds.contains(&f.kind));
            let list = LISTS.iter().position(|(_, kinds)| kinds.contains(&f.kind));
            (grid.unwrap_or(GRIDS.len()), list)
        });
        self.order = drawn.into_iter().map(|f| f.path.clone()).collect();
        self.selection.keep_shown(&self.order);
    }

    fn take_answers(&mut self) {
        let (results, past, refused, done) = {
            let mut shared = self.link.shared.lock().unwrap_or_else(|e| e.into_inner());
            (
                shared.results.take(),
                shared.past.take(),
                shared.refused.take(),
                shared.done.take(),
            )
        };
        if let Some(past) = past {
            self.past = past;
        }
        if let Some((n, answer)) = results
            && n == self.asked
        {
            self.searching = false;
            match answer {
                Ok(answer) => {
                    self.results = answer.files;
                    self.typed_filters = answer.filters;
                    self.only_kind = answer.only_kind;
                    self.error = None;
                    self.drop_a_type_filter_these_results_lack();
                }
                Err(e) => {
                    self.results.clear();
                    self.typed_filters.clear();
                    self.error = Some(e);
                }
            }
        }
        if let Some(refused) = refused {
            self.notice = Some((widgets::Tone::Error, refused));
        } else if let Some(done) = done {
            self.notice = Some((widgets::Tone::Info, done));
        }
    }

    fn drop_a_type_filter_these_results_lack(&mut self) {
        if let Some(e) = &self.filters.extension
            && !self.results.iter().any(|f| f.extension() == *e)
        {
            self.filters.extension = None;
        }
    }

    pub fn show(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        self.link.attach(ctx);
        let focused = ctx.input(|i| i.focused);
        if focused && !self.focused {
            self.catch_up_on_focus(ctx);
        }
        self.focused = focused;
        self.take_answers();
        ctx.accesskit_node_builder(egui::accesskit_root_id(), |node| node.set_label(TITLE));
        self.search_once_typing_pauses(ctx);
        self.remember_once_it_stands(ctx);
        if self.to_open.is_none() {
            self.shortcuts(ctx);
        }

        let p = theme::palette(ctx);
        let header = theme::header(ctx, self.kde_header.as_ref(), focused);
        self.header(root, p, header);
        let shown = self.shown();
        self.follow_what_is_shown(&shown);
        match self.chosen().as_slice() {
            [] => {}
            [f] => self.actions(root, p, f),
            files => self.actions_on_several(root, p, files),
        }
        let inset = widgets::content_inset(ctx.content_rect().width()) as i8;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(p.bg).inner_margin(egui::Margin {
                left: inset,
                right: 0,
                top: 4,
                bottom: 0,
            }))
            .show(root, |ui| {
                widgets::page_scroll(ui, "Results", f32::INFINITY, |ui| {
                    self.notice_line(ui);
                    self.results(ui, &shown);
                });
            });
        self.confirm_opening(ctx);
        self.focus_the_lead_once_uncovered(ctx);
    }

    fn confirm_opening(&mut self, ctx: &egui::Context) {
        let Some(files) = self.to_open.take() else {
            return;
        };
        let title = format!("Open {} files?", files.len());
        let dialog = widgets::Dialog::new(&title);
        let shown = dialog.show(ctx, |ui| {
            widgets::dialog_actions(ui, |ui| {
                let open = ui.add(Button::primary(format!("Open {}", files.len())));
                let cancel = ui.add(Button::ghost("Cancel"));
                if !open.has_focus() && !cancel.has_focus() {
                    open.request_focus();
                }
                (open.clicked(), cancel.clicked())
            })
        });
        let (open, cancel) = shown.inner;
        if open {
            self.open(&files);
        }
        if !(open || cancel || shown.closed) {
            self.to_open = Some(files);
        } else {
            self.focus_lead = true;
        }
    }

    /// Gives the focus back to the results after a dialog. egui refuses it to
    /// anything behind one until the frame after its last
    /// (pinned by `window::search::ui_tests::eleven_files_open_once_confirmed`).
    fn focus_the_lead_once_uncovered(&mut self, ctx: &egui::Context) {
        if !self.focus_lead {
            return;
        }
        if ctx.memory(|m| m.top_modal_layer().is_some()) {
            ctx.request_repaint();
            return;
        }
        self.focus_lead = false;
        if let Some(lead) = self.selection.lead() {
            ctx.memory_mut(|m| m.request_focus(result_id(lead)));
        }
    }

    fn catch_up_on_focus(&mut self, ctx: &egui::Context) {
        self.formats = super::saved_formats();
        self.link.send(Ask::Past);
        let look = super::saved_look();
        theme::use_mode(ctx, look.theme);
        theme::use_system_colours(ctx, look.system_colors);
        theme::follow_desktop(ctx);
        self.kde_header = theme::kde_header();
        vino_ui::window::follow_title_bar(ctx, &mut self.app_title_bar, look.system_title_bar);
        let scale = theme::text_scale();
        if scale != self.text_scale {
            self.text_scale = scale;
            ctx.set_zoom_factor(scale);
        }
    }

    fn search_once_typing_pauses(&mut self, ctx: &egui::Context) {
        let Some(at) = self.typed_at else {
            return;
        };
        let left = TYPING_PAUSE - (ctx.input(|i| i.time) - at);
        if left > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        } else if self.query.trim().chars().count() >= MIN_QUERY_CHARS {
            self.search();
        } else {
            self.typed_at = None;
        }
    }

    /// Ctrl+F or Ctrl+L goes back to the search field. Ctrl+D saves the search. Ctrl+C copies the
    /// selected files and Ctrl+A selects every result, but in the search field both are for its text
    /// (pinned by `window::search::ui_tests::ctrl_a_selects_the_results_only_outside_the_search_field`).
    fn shortcuts(&mut self, ctx: &egui::Context) {
        let (find, close, copy) = ctx.input_mut(|i| {
            let ctrl = i.modifiers.command && !i.modifiers.shift && !i.modifiers.alt;
            (
                i.consume_key(Modifiers::COMMAND, Key::F)
                    || i.consume_key(Modifiers::COMMAND, Key::L),
                i.consume_key(Modifiers::NONE, Key::Escape)
                    || (ctrl && (i.key_pressed(Key::W) || i.key_pressed(Key::Q))),
                i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
            )
        });
        if close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if find {
            self.focus_query = true;
        }
        if !self.searched.is_empty() && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D))
        {
            self.save_or_unsave();
        }
        let focused = ctx.memory(|m| m.focused());
        let in_the_results =
            focused.is_none_or(|id| self.order.iter().any(|path| id == result_id(path)));
        if in_the_results {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
                self.selection.all(&self.order);
            }
            if copy {
                self.act(Act::Copy, &self.chosen());
            }
        }
    }

    /// The query and the filters. With the app's title bar the window buttons go up in the corner
    /// and the filters keep the inset they gave up (pinned by
    /// `window::search::ui_tests::the_window_buttons_sit_in_the_top_right_corner`).
    fn header(&mut self, root: &mut egui::Ui, p: &theme::Palette, header: theme::Header) {
        egui::Panel::top("search-header")
            .show_separator_line(false)
            .frame(widgets::header_frame(header, p).inner_margin(egui::Margin {
                left: HEADER_INSET as i8,
                right: if self.app_title_bar {
                    vino_ui::window::BAR_GAP as i8
                } else {
                    HEADER_INSET as i8
                },
                top: 8,
                bottom: 14,
            }))
            .show(root, |ui| {
                let right_inset = if self.app_title_bar {
                    HEADER_INSET - vino_ui::window::BAR_GAP
                } else {
                    0.0
                };
                if self.app_title_bar {
                    vino_ui::window::drag(ui, ui.clip_rect(), "header");
                }
                ui.horizontal(|ui| self.query_row(ui, right_inset));
                ui.add_space(4.0);
                let width = ui.max_rect().right() - right_inset - ui.cursor().left();
                ui.allocate_ui(egui::vec2(width, 0.0), |ui| self.filter_bar(ui));
            });
    }

    /// Enter searches and keeps the field focused, so Enter again goes to the results.
    fn query_row(&mut self, ui: &mut egui::Ui, right_inset: f32) {
        ui.spacing_mut().item_spacing.x = 12.0;
        vino_ui::logo::search(ui, 28.0);
        let window_buttons = if self.app_title_bar {
            vino_ui::window::controls_width() + 12.0
        } else {
            0.0
        };
        let width =
            (ui.available_width() - 24.0 - right_inset - window_buttons).clamp(120.0, 640.0);
        let field = widgets::search_field(
            ui,
            &mut self.query,
            "Describe what you're looking for",
            "Search",
            width,
        );
        if self.focus_query {
            self.focus_query = false;
            field.request_focus();
        }
        if std::mem::take(&mut self.caret_to_end) {
            put_caret_at_the_end(ui, field.id, &self.query);
        }
        if field.changed() {
            if self.query.trim().is_empty() {
                self.forget_the_search();
            } else {
                self.typed_at = Some(ui.input(|i| i.time));
            }
        }
        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            if !self.query.trim().is_empty() {
                self.search();
            }
            field.request_focus();
        }
        let up_to_the_past = self.query.is_empty() && ui.input(|i| i.key_pressed(Key::ArrowUp));
        if field.has_focus() && (up_to_the_past || ui.input(|i| i.key_pressed(Key::ArrowDown))) {
            self.focus_first = true;
        }
        if self.searching {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                widgets::spinner(ui);
                let shown = ui.label(
                    RichText::new("Searching…")
                        .size(12.5)
                        .color(theme::palette(ui.ctx()).muted),
                );
                a11y::live(&shown);
            });
        }
        if self.app_title_bar {
            window_buttons_at_the_top(ui);
        }
    }

    fn actions(&mut self, root: &mut egui::Ui, p: &theme::Palette, f: &Found) {
        let mut chosen = None;
        action_bar(root, p).show(root, |ui| {
            let open = if f.timed() {
                format!("Play at {}", f.place())
            } else if f.place().is_empty() {
                "Open".to_owned()
            } else {
                format!("Open at {}", f.place())
            };
            let has_transcript = f.timed() && format_of(&f.path).is_none();
            let wide = ui.available_width() >= ACTIONS_BESIDE_PATH;
            let draw_path = |ui: &mut egui::Ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(tilde(Path::new(&f.path)))
                            .monospace()
                            .color(p.muted),
                    )
                    .truncate(),
                )
                .on_hover_text(&f.path);
            };
            let named = |r| a11y::for_what(r, f.name());
            let draw_open = |ui: &mut egui::Ui, chosen: &mut Option<Act>| {
                if named(ui.add(Button::primary(open.clone())))
                    .on_hover_text("Enter")
                    .clicked()
                {
                    *chosen = Some(Act::Open);
                }
            };
            let draw_transcript = |ui: &mut egui::Ui, chosen: &mut Option<Act>| {
                if has_transcript && named(ui.add(Button::tonal("Open transcript"))).clicked() {
                    *chosen = Some(Act::OpenTranscript);
                }
            };
            let draw_folder = |ui: &mut egui::Ui, chosen: &mut Option<Act>| {
                if named(ui.add(Button::secondary("Open folder"))).clicked() {
                    *chosen = Some(Act::OpenFolder);
                }
            };
            let draw_copy = |ui: &mut egui::Ui, chosen: &mut Option<Act>| {
                if named(ui.add(Button::secondary("Copy file")))
                    .on_hover_text("Ctrl+C")
                    .clicked()
                {
                    *chosen = Some(Act::Copy);
                }
            };
            let draw_similar = |ui: &mut egui::Ui, chosen: &mut Option<Act>| {
                if has_similar(f) && named(ui.add(Button::secondary("Find similar"))).clicked() {
                    *chosen = Some(Act::FindSimilar);
                }
            };
            if wide {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    tile(ui, f, 20.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        draw_open(ui, &mut chosen);
                        draw_transcript(ui, &mut chosen);
                        draw_folder(ui, &mut chosen);
                        draw_copy(ui, &mut chosen);
                        draw_similar(ui, &mut chosen);
                        ui.with_layout(Layout::left_to_right(Align::Center), draw_path);
                    });
                });
            } else {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    tile(ui, f, 20.0);
                    draw_path(ui);
                });
                ui.horizontal_wrapped(|ui| {
                    draw_open(ui, &mut chosen);
                    draw_transcript(ui, &mut chosen);
                    draw_folder(ui, &mut chosen);
                    draw_copy(ui, &mut chosen);
                    draw_similar(ui, &mut chosen);
                });
            }
        });
        if let Some(act) = chosen {
            self.act(act, std::slice::from_ref(f));
        }
    }

    fn actions_on_several(&mut self, root: &mut egui::Ui, p: &theme::Palette, files: &[Found]) {
        let mut chosen = None;
        let n = files.len();
        action_bar(root, p).show(root, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let count = ui.label(RichText::new(format!("{n} files selected")).color(p.muted));
                a11y::live(&count);
                let open = ui.add(Button::primary(format!("Open {n} files")));
                if open.on_hover_text("Enter").clicked() {
                    chosen = Some(Act::Open);
                }
                let copy = ui.add(Button::secondary(format!("Copy {n} files")));
                if copy.on_hover_text("Ctrl+C").clicked() {
                    chosen = Some(Act::Copy);
                }
            });
        });
        if let Some(act) = chosen {
            self.act(act, files);
        }
    }

    fn notice_line(&mut self, ui: &mut egui::Ui) {
        let Some((tone, notice)) = self.notice.clone() else {
            return;
        };
        if widgets::toast(ui.ctx(), tone, &notice) {
            self.notice = None;
        }
    }

    fn filter_bar(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui.ctx());
        let count = |kind| self.results.iter().filter(|f| f.kind == kind).count();
        let roots = self
            .link
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .roots
            .clone();
        let mut extensions: BTreeMap<String, usize> = BTreeMap::new();
        for f in &self.results {
            *extensions.entry(f.extension()).or_default() += 1;
        }
        let saved = (!self.searched.is_empty()).then(|| self.is_saved());
        let mut save = false;
        let names_on = self.formats.names_enabled() || count(Kind::Name) > 0;
        let filters = &mut self.filters;
        let wrap_at = ui.max_rect().right();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            for (on, label, kind) in [
                (&mut filters.images, "Images", Kind::Image),
                (&mut filters.text, "Text", Kind::Text),
                (&mut filters.documents, "Documents", Kind::Document),
                (&mut filters.code, "Code", Kind::Code),
                (&mut filters.sessions, "Sessions", Kind::Session),
                (&mut filters.media, "Media", Kind::Media),
            ] {
                widgets::toggle_chip(ui, on, label, Some(count(kind)));
            }
            if names_on {
                widgets::toggle_chip(ui, &mut filters.names, BY_NAME, Some(count(Kind::Name)));
            }
            keep_the_menus_together(ui, p, wrap_at);

            let folder = filters
                .folder
                .as_deref()
                .map_or("All folders".to_owned(), |r| tilde(Path::new(r)));
            menu(ui, Icon::Folder, "Folder", folder, wrap_at, |ui| {
                ui.selectable_value(&mut filters.folder, None, "All folders");
                for root in &roots {
                    ui.selectable_value(
                        &mut filters.folder,
                        Some(root.clone()),
                        tilde(Path::new(root)),
                    );
                }
            });
            menu(
                ui,
                Icon::Clock,
                "Modified",
                filters.modified.label().to_owned(),
                wrap_at,
                |ui| {
                    for m in Modified::ALL {
                        ui.selectable_value(&mut filters.modified, m, m.label());
                    }
                },
            );
            let selected = filters
                .extension
                .as_deref()
                .map_or("All types".to_owned(), type_name);
            menu(ui, Icon::File, "File type", selected, wrap_at, |ui| {
                ui.selectable_value(&mut filters.extension, None, "All types");
                for (e, n) in &extensions {
                    let name = format!("{} ({n})", type_name(e));
                    ui.selectable_value(&mut filters.extension, Some(e.clone()), name);
                }
            });

            if *filters != Filters::default()
                && ui.add(Button::ghost("Clear filters").small()).clicked()
            {
                *filters = Filters::default();
            }
            if let Some(saved) = saved {
                let (text, hint) = if saved {
                    ("Saved", "Remove from saved searches (Ctrl+D)")
                } else {
                    ("Save search", "Keep this search and its filters (Ctrl+D)")
                };
                let button = Button::ghost(text).icon(Icon::Pin).small();
                save = ui.add(button).on_hover_text(hint).clicked();
            }
        });
        if save {
            self.save_or_unsave();
        }
    }

    fn results(&mut self, ui: &mut egui::Ui, shown: &[Found]) {
        let p = theme::palette(ui.ctx());
        ui.add_space(8.0);
        self.like_chip(ui);
        if let Some(e) = self.error.clone() {
            let label = ui.add(
                egui::Label::new(RichText::new(format!("Search failed: {e}")).color(p.error))
                    .wrap(),
            );
            a11y::live(&label);
            ui.add_space(6.0);
            if ui
                .add(Button::secondary("Retry").icon(Icon::Refresh).small())
                .clicked()
            {
                self.retry();
            }
            return;
        }
        self.typed_filter_chips(ui);
        let status = if self.searching && self.results.is_empty() {
            Some(RichText::new("Searching…").color(p.muted))
        } else if self.nothing_asked() {
            let hint = if self.query.trim().is_empty() {
                "Describe a topic, snippet, or photo to search your files."
            } else {
                "Press Enter to search."
            };
            Some(RichText::new(hint).color(p.muted))
        } else if self.results.is_empty() {
            let none = match (&self.like, self.formats.turned_off(&self.only_kind)) {
                (Some(like), _) => format!("No files similar to “{}” found.", like.name()),
                (None, Some(off)) => off.to_owned(),
                (None, None) => format!("No results found for “{}”.", self.searched),
            };
            Some(RichText::new(none).color(p.muted))
        } else if shown.is_empty() {
            Some(RichText::new("No results match the filters.").color(p.muted))
        } else {
            None
        };
        if let Some(status) = status {
            let label = ui.add(egui::Label::new(status).wrap());
            a11y::live(&label);
            if self.nothing_asked() && self.query.trim().is_empty() {
                self.past_searches(ui);
                self.examples(ui);
            }
            return;
        }
        let mut first = std::mem::take(&mut self.focus_first);
        let of = |kinds: &[Kind]| -> Vec<&Found> {
            shown.iter().filter(|f| kinds.contains(&f.kind)).collect()
        };
        let mut any = false;
        for (title, kinds) in GRIDS {
            let tiles = of(&kinds);
            if !tiles.is_empty() {
                if std::mem::replace(&mut any, true) {
                    ui.add_space(10.0);
                }
                section(ui, title, tiles.len());
                self.grid(ui, title, &tiles, &mut first);
            }
        }
        for (title, kinds) in LISTS {
            let files = of(kinds);
            if !files.is_empty() {
                if std::mem::replace(&mut any, true) {
                    ui.add_space(10.0);
                }
                section(ui, title, files.len());
                self.list(ui, title, &files, &mut first);
            }
        }
    }

    /// The filters read from the query, each a button that takes it out. Off
    /// while the box says something else, which taking one out would undo, and
    /// until a search under way brings its own.
    fn typed_filter_chips(&mut self, ui: &mut egui::Ui) {
        if self.typed_filters.is_empty() {
            return;
        }
        let p = theme::palette(ui.ctx());
        let current = !self.searching && self.query.trim() == self.searched;
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            ui.label(
                RichText::new("Filters in your search")
                    .size(12.5)
                    .color(p.muted),
            );
            for f in &self.typed_filters {
                let button = Button::tonal(f.words.as_str()).icon(Icon::Close).small();
                let chip = ui
                    .add_enabled(current, button)
                    .on_hover_text("Remove from the search");
                ui.ctx().accesskit_node_builder(chip.id, |node| {
                    node.set_label(format!("Remove filter: {}", f.words));
                });
                if chip.clicked() {
                    chosen = Some(f.query_without.clone());
                }
            }
        });
        ui.add_space(8.0);
        if let Some(query) = chosen {
            self.search_for(query);
        }
    }

    /// The file the results are like, a button that goes back to the search it
    /// was found by.
    fn like_chip(&mut self, ui: &mut egui::Ui) {
        let Some(like) = &self.like else {
            return;
        };
        let p = theme::palette(ui.ctx());
        let hint = if like.back.is_empty() {
            "Clear".to_owned()
        } else {
            format!("Back to “{}”", like.back)
        };
        let back = ui
            .horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                ui.label(RichText::new("Similar to").size(12.5).color(p.muted));
                let chip = ui
                    .add(Button::tonal(like.name()).icon(Icon::Close).small())
                    .on_hover_text(hint);
                ui.ctx().accesskit_node_builder(chip.id, |node| {
                    node.set_label(format!("Remove filter: similar to {}", like.name()));
                });
                chip.clicked().then(|| like.back.clone())
            })
            .inner;
        ui.add_space(8.0);
        if let Some(query) = back {
            self.search_for(query);
        }
    }

    fn past_searches(&mut self, ui: &mut egui::Ui) {
        if self.past.is_empty() {
            return;
        }
        let past = self.past.clone();
        let (saved, recent): (Vec<_>, Vec<_>) = past.iter().partition(|s| s.saved);
        let listed = if self.all_past {
            recent.len()
        } else {
            past::FEW
        };
        ui.set_max_width(ui.available_width().min(760.0));
        for (title, searches) in [
            ("Saved searches", &saved[..]),
            ("Recent searches", &recent[..recent.len().min(listed)]),
        ] {
            if searches.is_empty() {
                continue;
            }
            ui.add_space(6.0);
            heading(ui, title, title, "");
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for search in searches {
                    self.past_row(ui, search);
                }
            });
        }
        if recent.len() > listed {
            ui.add_space(6.0);
            let more = Button::ghost(format!("Show {} more", recent.len() - listed));
            if ui.add(more.small()).clicked() {
                self.all_past = true;
            }
        }
        ui.add_space(10.0);
        heading(ui, "Try a search", "Try a search", "");
    }

    /// Enter runs it, Ctrl+D saves it or undoes that, and Shift+Delete removes it.
    fn past_row(&mut self, ui: &mut egui::Ui, s: &Past) {
        let p = theme::palette(ui.ctx());
        let bg = ui.painter().add(egui::Shape::Noop);
        let size = egui::vec2(ui.available_width(), PAST_ROW);
        let (rect, row) = ui.allocate_exact_size(size, Sense::click());
        let summary = s.filters.summary(self.formats.names_enabled());
        let name = if summary.is_empty() {
            s.query.clone()
        } else {
            format!("{}, {summary}", s.query)
        };
        row.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, &name));
        if std::mem::take(&mut self.focus_first) {
            row.request_focus();
        }
        widgets::paint_list_row(ui, bg, rect, &row, false);

        let (mut keep, mut forget) = (false, false);
        let inside = egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(10.0, 0.0)))
            .layout(Layout::right_to_left(Align::Center));
        ui.scope_builder(inside, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let small = |ui: &mut egui::Ui, icon, name: String| {
                let (ghost, size) = (widgets::ButtonKind::Ghost, widgets::ButtonSize::Small);
                widgets::icon_button_sized(ui, ghost, size, icon, &name).clicked()
            };
            forget = small(ui, Icon::Close, format!("Remove {}", s.query));
            if !s.saved {
                keep = small(ui, Icon::Pin, format!("Save {}", s.query));
            }
            if !summary.is_empty() {
                let text = RichText::new(&summary).size(12.5).color(p.muted);
                let half = ui.available_width() / 2.0;
                let label = egui::Label::new(text).truncate().selectable(false);
                let shown = ui.scope(|ui| {
                    ui.set_max_width(half);
                    ui.add(label)
                });
                a11y::decorative(ui, shown.inner.id);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let icon = if s.saved { Icon::Pin } else { Icon::Clock };
                icons::icon(ui, icon, 16.0, p.muted);
                let label = egui::Label::new(&s.query).truncate().selectable(false);
                let label = ui.add(label);
                a11y::decorative(ui, label.id);
            });
        });
        if row.has_focus() {
            ui.input_mut(|i| {
                keep |= i.consume_key(Modifiers::COMMAND, Key::D);
                forget |= i.consume_key(Modifiers::SHIFT, Key::Delete);
            });
        }

        if forget {
            self.link.send(Ask::Forget(s.query.clone()));
        } else if keep {
            self.link.send(if s.saved {
                Ask::Unsave(s.query.clone())
            } else {
                Ask::Save(s.query.clone(), s.filters.to_text())
            });
        } else if row.clicked() {
            self.fill(s.query.clone());
            self.filters = s.filters.clone();
            self.search();
        }
    }

    /// Searches to click, each with what it shows: beside it, or under it in a
    /// narrow window.
    fn examples(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette(ui.ctx());
        let mut first = std::mem::take(&mut self.focus_first);
        let mut chosen = None;
        ui.add_space(12.0);
        let mut example = |ui: &mut egui::Ui, e: &examples::Example| {
            let button = ui.add(Button::secondary(e.query).icon(Icon::Search).small());
            if std::mem::take(&mut first) {
                button.request_focus();
            }
            if button.clicked() {
                chosen = Some(e.query);
            }
            ui.label(RichText::new(e.shows).size(12.5).color(p.muted));
        };
        if ui.available_width() >= widgets::COMPACT_MAX {
            egui::Grid::new("examples")
                .num_columns(2)
                .spacing([16.0, 10.0])
                .show(ui, |ui| {
                    for e in examples::for_formats(&self.formats) {
                        example(ui, e);
                        ui.end_row();
                    }
                });
        } else {
            for e in examples::for_formats(&self.formats) {
                example(ui, e);
                ui.add_space(6.0);
            }
        }
        if let Some(query) = chosen {
            self.fill(query.to_owned());
            self.search();
        }
    }

    fn grid(&mut self, ui: &mut egui::Ui, title: &str, images: &[&Found], first: &mut bool) {
        ui.horizontal_wrapped(|ui| {
            result_list(ui, title);
            ui.spacing_mut().item_spacing = egui::vec2(12.0, 12.0);
            let columns = ((ui.available_width() + 12.0) / (TILE + 12.0)).max(1.0) as usize;
            let mut to = None;
            for (i, f) in images.iter().enumerate() {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(TILE, TILE + TILE_LABEL), Sense::hover());
                let response = ui.interact(rect, result_id(&f.path), Sense::click());
                if ui.is_rect_visible(rect) {
                    self.tile(ui, rect, &response, f);
                }
                self.respond(ui, &response, f, first);
                to = to.or_else(|| arrows(ui, &response, i, images.len(), columns, 1));
            }
            self.move_to(ui, to.map(|i| images[i]));
        });
    }

    fn tile(&mut self, ui: &egui::Ui, rect: egui::Rect, response: &egui::Response, f: &Found) {
        let p = theme::palette(ui.ctx());
        let selected = self.selection.has(&f.path);
        let picture = egui::Rect::from_min_size(rect.min, egui::vec2(TILE, TILE));
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect.expand(SELECTED_TILE_EDGE), TILE_RADIUS, p.tint);
        }
        painter.rect_filled(picture, TILE_RADIUS, p.field);
        match self.thumbs.get(ui.ctx(), &f.path) {
            Thumb::Ready(texture) => {
                let size = texture.resolution_vec2();
                let fit = (picture.size() / size).min_elem();
                let at = egui::Rect::from_center_size(picture.center(), size * fit);
                painter.image(
                    texture.id(),
                    at,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            Thumb::Loading => {}
            Thumb::Failed => file_tile::paint(
                painter,
                egui::Rect::from_center_size(picture.center(), egui::vec2(GRID_TILE, GRID_TILE)),
                format_of(&f.path).unwrap_or(Format::Image),
            ),
        }
        let name = egui::Rect::from_min_max(egui::pos2(rect.left(), picture.bottom()), rect.max);
        let galley = painter.layout(
            f.name().to_owned(),
            FontId::proportional(12.5),
            p.text,
            TILE,
        );
        let clipped = painter.with_clip_rect(name);
        clipped.galley(
            egui::pos2(
                name.center().x - galley.size().x.min(TILE) / 2.0,
                name.top() + 6.0,
            ),
            galley,
            p.text,
        );
        if selected {
            widgets::paint_ring(ui, picture, TILE_RADIUS);
        } else if response.has_focus() {
            painter.rect_stroke(
                picture,
                TILE_RADIUS,
                egui::Stroke::new(2.0_f32, p.muted),
                egui::StrokeKind::Inside,
            );
        } else if response.hovered() {
            painter.rect_stroke(
                picture,
                TILE_RADIUS,
                egui::Stroke::new(1.0_f32, p.edge),
                egui::StrokeKind::Inside,
            );
        }
    }

    fn list(&mut self, ui: &mut egui::Ui, title: &str, texts: &[&Found], first: &mut bool) {
        ui.vertical(|ui| {
            result_list(ui, title);
            ui.set_max_width(ui.available_width().min(760.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut to = None;
            let mut last_rect = None;
            for (i, f) in texts.iter().enumerate() {
                let response = self.row(ui, f);
                last_rect = Some(response.rect);
                self.respond(ui, &response, f, first);
                to = to.or_else(|| arrows(ui, &response, i, texts.len(), 1, 0));
            }
            if let Some(rect) = last_rect {
                widgets::paint_list_end(ui, rect);
            }
            self.move_to(ui, to.map(|i| texts[i]));
        });
    }

    fn row(&mut self, ui: &mut egui::Ui, f: &Found) -> egui::Response {
        let p = theme::palette(ui.ctx());
        let selected = self.selection.has(&f.path);
        let width = ui.available_width();
        let bg = ui.painter().add(egui::Shape::Noop);
        let inner = egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(10, 10))
            .show(ui, |ui| {
                ui.set_width(width - 20.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    tile(ui, f, 30.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let place = f.place();
                        let mut detail = tilde(f.folder());
                        if !place.is_empty() {
                            detail = format!("{detail}, {place}");
                        }
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&detail).color(p.muted).size(12.5),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(f.name()).family(theme::semibold()),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                });
                            });
                        });
                        if !f.snippet.is_empty() {
                            ui.add(
                                egui::Label::new(RichText::new(&f.snippet).size(13.0))
                                    .wrap()
                                    .selectable(false),
                            );
                        }
                    });
                });
            });
        let rect = inner.response.rect;
        let response = ui.interact(rect, result_id(&f.path), Sense::click());
        widgets::paint_list_row(ui, bg, rect, &response, selected);
        a11y::decorative(ui, inner.response.id);
        response
    }

    /// Focus and select `f`, which an arrow key moved to, or select up to it with Shift; egui's own arrow-key move is dropped
    /// because it goes to the nearest widget, often the wrong one in a wrapped grid.
    fn move_to(&mut self, ui: &egui::Ui, f: Option<&Found>) {
        if let Some(f) = f {
            ui.memory_mut(|m| {
                m.request_focus(result_id(&f.path));
                m.move_focus(egui::FocusDirection::None);
            });
            if ui.input(|i| i.modifiers.shift) {
                self.selection.extend_to(&f.path, &self.order);
            } else {
                self.selection.only(&f.path);
            }
        }
    }

    fn respond(&mut self, ui: &egui::Ui, response: &egui::Response, f: &Found, first: &mut bool) {
        let selected = self.selection.has(&f.path);
        let mut name = f.name().to_owned();
        let place = f.place();
        if !place.is_empty() {
            name = format!("{name}, {place}");
        }
        name = format!("{name}, in {}", tilde(f.folder()));
        if !f.snippet.is_empty() {
            name = format!("{name}: {}", f.snippet);
        }
        a11y::list_box_option(response, &name, selected);
        hover_preview(response, f, (self.now)());
        let enter = response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if std::mem::take(first) {
            response.request_focus();
            self.selection.only(&f.path);
        } else if response.clicked() && !enter {
            response.request_focus();
            self.click(f, ui.input(|i| i.modifiers));
        } else if response.gained_focus()
            && !self.selection.several()
            && self.selection.lead() != Some(&f.path)
        {
            self.selection.only(&f.path);
        }
        let double_click = response.double_clicked() && ui.input(|i| i.modifiers.is_none());
        if double_click || enter {
            self.act(Act::Open, &self.chosen_with(f));
        }
        response.context_menu(|ui| {
            if !self.selection.has(&f.path) {
                self.selection.only(&f.path);
            }
            if self.selection.several() {
                self.menu_for_several(ui);
                return;
            }
            for (text, icon, act) in [
                ("Open", Icon::File, Act::Open),
                ("Open folder", Icon::Folder, Act::OpenFolder),
                ("Copy file", Icon::Copy, Act::Copy),
                ("Find similar", Icon::Search, Act::FindSimilar),
            ] {
                if act == Act::FindSimilar && !has_similar(f) {
                    continue;
                }
                if ui.add(MenuItem::new(text).icon(icon)).clicked() {
                    self.act(act, std::slice::from_ref(f));
                }
            }
        });
    }

    fn menu_for_several(&mut self, ui: &mut egui::Ui) {
        let files = self.chosen();
        let n = files.len();
        for (text, icon, act) in [
            (format!("Open {n} files"), Icon::File, Act::Open),
            (format!("Copy {n} files"), Icon::Copy, Act::Copy),
        ] {
            if ui.add(MenuItem::new(&text).icon(icon)).clicked() {
                self.act(act, &files);
            }
        }
    }

    /// Ctrl adds `f` to the selection or takes it out, and Shift selects up to it.
    fn click(&mut self, f: &Found, modifiers: Modifiers) {
        if modifiers.shift {
            self.selection.extend_to(&f.path, &self.order);
        } else if modifiers.command {
            self.selection.toggle(&f.path);
        } else {
            self.selection.only(&f.path);
        }
    }
}

fn action_bar(root: &egui::Ui, p: &theme::Palette) -> egui::Panel {
    let inset = widgets::content_inset(root.ctx().content_rect().width()).min(20.0) as i8;
    egui::Panel::bottom("actions")
        .show_separator_line(false)
        .frame(
            egui::Frame::NONE
                .fill(p.surface)
                .stroke(egui::Stroke::new(1.0_f32, p.rule))
                .inner_margin(egui::Margin::symmetric(inset, 10)),
        )
}

fn result_list(ui: &egui::Ui, name: &str) {
    a11y::list_box(ui, name);
    ui.ctx()
        .accesskit_node_builder(ui.unique_id(), |node| node.set_multiselectable());
}

/// In-context hover card for a search result: full filename, path, match
/// location, relative modified time, and snippet without leaving the results.
fn hover_preview(response: &egui::Response, f: &Found, now: i64) {
    let title = f.name().to_owned();
    let full_path = tilde(Path::new(&f.path));
    let mut meta = Vec::new();
    let place = f.place();
    if !place.is_empty() {
        meta.push(place);
    }
    if f.mtime > 0 {
        meta.push(relative_age(now, f.mtime));
    }
    let meta = meta.join(" · ");
    let snippet = f.snippet.clone();
    response.clone().on_hover_ui(move |ui| {
        let p = theme::palette(ui.ctx());
        ui.set_max_width(widgets::popup_width(ui.ctx(), 280.0));
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.add(
            egui::Label::new(
                RichText::new(&title)
                    .size(13.5)
                    .family(theme::semibold())
                    .color(p.text),
            )
            .wrap(),
        );
        ui.add(
            egui::Label::new(
                RichText::new(&full_path)
                    .monospace()
                    .size(11.5)
                    .color(p.muted),
            )
            .wrap(),
        );
        if !meta.is_empty() {
            widgets::small(ui, &meta);
        }
        if !snippet.is_empty() {
            ui.add_space(2.0);
            ui.add(egui::Label::new(RichText::new(&snippet).size(12.5).color(p.text)).wrap());
        }
    });
}

/// `Control1.Similar` compares every kind but audio and video, by contents.
fn has_similar(f: &Found) -> bool {
    !matches!(f.kind, Kind::Media | Kind::Name)
}

fn relative_age(now: i64, mtime: i64) -> String {
    let days = ((now - mtime).max(0)) / DAY;
    match days {
        0 => "Modified today".to_owned(),
        1 => "Modified yesterday".to_owned(),
        2..=29 => format!("Modified {days} days ago"),
        30..=364 => {
            let months = (days / 30).max(1);
            let s = if months == 1 { "" } else { "s" };
            format!("Modified {months} month{s} ago")
        }
        _ => {
            let years = (days / 365).max(1);
            let s = if years == 1 { "" } else { "s" };
            format!("Modified {years} year{s} ago")
        }
    }
}

/// A vinoWhisper session bundle's extension (the indexer's `extract::session::EXTENSION`).
const SESSION: &str = "vwsession";

/// A file's tile: vino-ui's for its format, so a file looks the same here as in vinoSpeak; the
/// vinoWhisper logo for a session or a recording found in one.
fn tile(ui: &mut egui::Ui, f: &Found, size: f32) -> egui::Response {
    match format_of(&f.path) {
        Some(format) => file_tile::file(ui, format, size),
        None => logo::whisper(ui, size),
    }
}

fn format_of(path: &str) -> Option<Format> {
    let path = Path::new(path);
    let session = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(SESSION));
    (!session).then(|| Format::of(path))
}

fn arrows(
    ui: &egui::Ui,
    response: &egui::Response,
    i: usize,
    len: usize,
    down: usize,
    across: usize,
) -> Option<usize> {
    if !response.has_focus() {
        return None;
    }
    let key = |k| {
        ui.input(|input| {
            let m = input.modifiers;
            input.key_pressed(k) && (m.is_none() || m.shift_only())
        })
    };
    let to = if key(Key::ArrowDown) {
        i.checked_add(down)
    } else if key(Key::ArrowUp) {
        i.checked_sub(down)
    } else if across > 0 && key(Key::ArrowRight) {
        i.checked_add(across)
    } else if across > 0 && key(Key::ArrowLeft) {
        i.checked_sub(across)
    } else {
        None
    };
    to.filter(|&to| to < len)
}

/// A result's own id: one from its place in the layout changes when the action bar appears, which
/// would drop its focus.
fn result_id(path: &str) -> egui::Id {
    egui::Id::unique(("vinosearch-result", path))
}

fn put_caret_at_the_end(ui: &egui::Ui, field: egui::Id, text: &str) {
    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), field).unwrap_or_default();
    let end = egui::text::CCursor::end_of_str(text);
    let caret = egui::text::CCursorRange::one(end);
    state.cursor.set_char_range(Some(caret));
    state.store(ui.ctx(), field);
}

/// A filter's menu with an icon before it, named by `label` for a screen reader and kept on one
/// line with its icon when the bar wraps at `wrap_at` (a wrapping row's own width grows with what
/// overflows it; a group of its own doesn't wrap as a widget does, so the combo goes on to the next
/// row).
fn menu(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    selected: String,
    wrap_at: f32,
    items: impl FnOnce(&mut vino_ui::ComboUi<'_>),
) {
    let p = theme::palette(ui.ctx());
    let left = ui.cursor().left();
    if left > ui.max_rect().left() && wrap_at - left < MENU_ICON + MENU_MIN {
        ui.end_row();
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        icons::icon(ui, icon, 16.0, p.muted);
        let shown = widgets::combo(ui, label, selected, MENU_WIDTH).show_ui(ui, items);
        ui.ctx()
            .accesskit_node_builder(shown.response.id, |node| node.set_label(label));
    });
}

fn keep_the_menus_together(ui: &mut egui::Ui, p: &theme::Palette, wrap_at: f32) {
    const MENUS: f32 = 3.0 * (MENU_ICON + MENU_WIDTH) + 2.0 * 8.0;
    if wrap_at - ui.cursor().left() < 1.0 + 8.0 + MENUS {
        ui.end_row();
    } else {
        let (rule, _) = ui.allocate_exact_size(egui::vec2(1.0, 20.0), Sense::hover());
        ui.painter().rect_filled(rule, 0.0, p.rule);
    }
}

/// At the row's top, not centred on the taller field (pinned by
/// `window::search::ui_tests::the_window_buttons_sit_in_the_top_right_corner`).
fn window_buttons_at_the_top(ui: &mut egui::Ui) {
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(vino_ui::window::controls_width(), vino_ui::window::BUTTON),
            Layout::right_to_left(Align::Center),
            vino_ui::window::controls,
        );
    });
}

fn type_name(extension: &str) -> String {
    if extension.is_empty() {
        "No extension".to_owned()
    } else {
        extension.to_uppercase()
    }
}

fn section(ui: &mut egui::Ui, title: &str, n: usize) {
    ui.add_space(8.0);
    heading(ui, title, &format!("{title} ({n})"), &n.to_string());
}

/// A heading with `count` after it, said as `name`.
fn heading(ui: &mut egui::Ui, title: &str, name: &str, count: &str) {
    let p = theme::palette(ui.ctx());
    let shown = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let label = ui.label(
                RichText::new(title)
                    .size(12.0)
                    .family(theme::semibold())
                    .color(p.muted),
            );
            a11y::decorative(ui, label.id);
            let count = ui.label(RichText::new(count).size(12.0).color(p.muted));
            a11y::decorative(ui, count.id);
        })
        .response;
    a11y::heading(&shown, name, 2);
    ui.add_space(6.0);
}

impl vino_ui::eframe::App for SearchWindow {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        vino_ui::input::faster_touchpad(raw);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut vino_ui::eframe::Frame) {
        self.show(ui);
        if self.app_title_bar {
            vino_ui::window::edges(ui);
        }
    }
}

pub fn run(app_id: &str, start: Start<'_>) -> ExitCode {
    let look = super::saved_look();
    let app_title_bar = vino_ui::window::app_title_bar_unless(look.system_title_bar);
    let options = vino_ui::eframe::NativeOptions {
        viewport: vino_ui::window::viewport(
            egui::ViewportBuilder::default()
                .with_title(TITLE)
                .with_app_id(app_id)
                .with_inner_size([960.0, 680.0])
                .with_min_inner_size([360.0, 320.0]),
            app_title_bar,
        ),
        glow_options: vino_ui::eframe::egui_glow::GlowConfiguration {
            vsync: false,
            ..Default::default()
        },
        ..Default::default()
    };
    let (query, like) = match start {
        Start::Query(query) => (query.to_owned(), None),
        Start::Similar(path) => (String::new(), Some(path.to_owned())),
    };
    let result = vino_ui::eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            theme::use_mode(&cc.egui_ctx, look.theme);
            theme::use_system_colours(&cc.egui_ctx, look.system_colors);
            let mut window = SearchWindow::with(&query, source::Runner::default());
            if let Some(path) = like {
                window.find_similar(path);
            }
            window.app_title_bar = app_title_bar;
            window.formats = super::saved_formats();
            window.text_scale = theme::text_scale();
            cc.egui_ctx.set_zoom_factor(window.text_scale);
            Ok(Box::new(window))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("vinosearch-settings: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod ui_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// The lists vinoSearch indexes by aren't reachable from this crate; vino-ui's own test walks
    /// them. This checks the tile for each kind, and that a session gets the logo.
    #[test]
    fn a_file_gets_the_tile_of_its_format_and_a_session_the_logo() {
        assert_eq!(format_of("/a/b.PDF"), Some(Format::Pdf));
        assert_eq!(format_of("/a/b.odt"), Some(Format::Writing));
        assert_eq!(format_of("/a/b.pptx"), Some(Format::Slides));
        assert_eq!(format_of("/a/b.epub"), Some(Format::Book));
        assert_eq!(format_of("/a/b.srt"), Some(Format::Subtitles));
        assert_eq!(format_of("/a/b.md"), Some(Format::Markdown));
        assert_eq!(format_of("/a/b.csv"), Some(Format::Sheet));
        assert_eq!(format_of("/a/b.py"), Some(Format::Code));
        assert_eq!(format_of("/a/b.jpg"), Some(Format::Image));
        assert_eq!(format_of("/a/b.txt"), Some(Format::Plain));
        assert_eq!(format_of("/a/Makefile"), Some(Format::Plain));
        assert_eq!(format_of("/t/2026-10-29-101500.vwsession"), None);
        assert_eq!(format_of("/t/a.VWSESSION"), None);
    }
}
