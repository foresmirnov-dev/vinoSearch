//! The search window as a screen reader sees it, against a fake source: no
//! bus, no runner, no wl-copy. Its photos are real PNGs in a temp folder, so
//! the grid shows decoded thumbnails.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use vino_ui::eframe::egui::accesskit::Role;
use vino_ui::eframe::egui::{Theme, accesskit};
use vino_ui::egui_kittest::kittest::{NodeT, Queryable};
use vino_ui::egui_kittest::{Harness, Node};

use super::source::Answer;
use super::*;

const NOW: i64 = 1_800_000_000;

/// Answers every query with the same files, and notes what it was asked.
struct Fake {
    results: Vec<Found>,
    asked: Arc<Mutex<Vec<Ask>>>,
    past: Vec<Past>,
}

impl Source for Fake {
    fn prepare(&mut self) {}

    fn search(&mut self, query: &str) -> Result<Vec<Found>, String> {
        self.asked
            .lock()
            .unwrap()
            .push(Ask::Search(0, query.to_owned()));
        if query == "fail" {
            return Err("the worker has stopped".into());
        }
        Ok(self.results.clone())
    }

    /// One, for "archive" alone.
    fn names(&mut self, query: &str) -> Vec<Found> {
        let zip = found("/srv/old/archive.zip", Kind::Name, "", "", 0, 3);
        (query == "archive").then_some(zip).into_iter().collect()
    }

    /// Everything but the file itself; "budget.pdf" can't be compared.
    fn similar(&mut self, path: &str) -> Result<Vec<Found>, String> {
        self.asked
            .lock()
            .unwrap()
            .push(Ask::Similar(0, path.to_owned()));
        if path.ends_with("budget.pdf") {
            return Err("nothing in the index to compare".into());
        }
        let others = self.results.iter().filter(|f| f.path != path);
        Ok(others.cloned().collect())
    }

    /// Reads "pdfs" and "over 5 mb" as the runner does.
    fn filters(&mut self, query: &str) -> Vec<TypedFilter> {
        let filter = |words: &str, without: &str| TypedFilter {
            words: words.to_owned(),
            query_without: without.to_owned(),
        };
        match query {
            "pdfs about tents over 5 mb" => vec![
                filter("pdfs", "tents over 5 mb"),
                filter("over 5 mb", "pdfs about tents"),
            ],
            "tents over 5 mb" => vec![filter("over 5 mb", "tents")],
            "over 5 mb" => vec![filter("over 5 mb", "")],
            _ => Vec::new(),
        }
    }

    fn only_kind(&mut self, query: &str) -> String {
        let of_videos = query.starts_with("videos");
        let kind = if of_videos { "media" } else { "" };
        kind.to_owned()
    }

    fn past(&mut self) -> Vec<Past> {
        self.past.clone()
    }

    fn remember(&mut self, query: &str, filters: &str) {
        self.asked
            .lock()
            .unwrap()
            .push(Ask::Remember(query.to_owned(), filters.to_owned()));
    }

    fn save(&mut self, query: &str, filters: &str) -> Result<(), String> {
        self.past.retain(|s| s.query != query);
        self.past.insert(0, past(query, filters, true));
        Ok(())
    }

    fn unsave(&mut self, query: &str) -> Result<(), String> {
        for s in self.past.iter_mut().filter(|s| s.query == query) {
            s.saved = false;
        }
        Ok(())
    }

    fn forget(&mut self, query: &str) -> Result<(), String> {
        self.past.retain(|s| s.query != query);
        Ok(())
    }

    fn roots(&mut self) -> Result<Vec<String>, String> {
        Ok(vec!["/srv/notes".into(), "/srv/photos".into()])
    }

    fn open(&mut self, path: &str, at: u32) -> Result<(), String> {
        self.asked
            .lock()
            .unwrap()
            .push(Ask::Open(path.to_owned(), at));
        Ok(())
    }

    fn play(&mut self, path: &str, second: u32) -> Result<(), String> {
        self.asked
            .lock()
            .unwrap()
            .push(Ask::Play(path.to_owned(), second));
        Ok(())
    }

    fn open_folder(&mut self, path: &str) -> Result<(), String> {
        self.asked
            .lock()
            .unwrap()
            .push(Ask::OpenFolder(path.to_owned()));
        Ok(())
    }

    fn copy(&mut self, paths: &[String]) -> Result<(), String> {
        self.asked.lock().unwrap().push(Ask::Copy(paths.to_vec()));
        Ok(())
    }
}

fn past(query: &str, filters: &str, saved: bool) -> Past {
    Past {
        query: query.to_owned(),
        filters: Filters::from_text(filters),
        saved,
    }
}

fn photos(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vinosearch-search-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, colour) in [("beach.png", [40, 120, 220]), ("dog.png", [180, 120, 40])] {
        image::RgbImage::from_pixel(400, 300, image::Rgb(colour))
            .save(dir.join(file))
            .unwrap();
    }
    dir
}

fn found(path: &str, kind: Kind, snippet: &str, unit: &str, at: u32, age_days: i64) -> Found {
    Found {
        path: path.to_owned(),
        kind,
        score: 0.7,
        snippet: snippet.to_owned(),
        unit: unit.to_owned(),
        at,
        mtime: NOW - age_days * DAY,
    }
}

fn results(photos: &Path) -> Vec<Found> {
    let photo = |name: &str| photos.join(name).display().to_string();
    vec![
        found(
            "/srv/notes/trip.md",
            Kind::Text,
            "Packed the tent and drove to the coast",
            "line",
            12,
            2,
        ),
        found(
            "/srv/notes/budget.pdf",
            Kind::Document,
            "Camping gear: 240 dollars",
            "page",
            3,
            40,
        ),
        found(&photo("beach.png"), Kind::Image, "", "", 0, 1),
        found(&photo("dog.png"), Kind::Image, "", "", 0, 400),
    ]
}

type Asked = Arc<Mutex<Vec<Ask>>>;

fn window(query: &str, name: &str) -> (SearchWindow, Asked, PathBuf) {
    window_with(query, name, Vec::new())
}

fn window_with(query: &str, name: &str, past: Vec<Past>) -> (SearchWindow, Asked, PathBuf) {
    let dir = photos(name);
    let asked = Asked::default();
    let fake = Fake {
        results: results(&dir),
        asked: Arc::clone(&asked),
        past,
    };
    let mut w = SearchWindow::with(query, fake);
    w.now = || NOW;
    (w, asked, dir)
}

fn harness(w: SearchWindow, size: [f32; 2]) -> Harness<'static, SearchWindow> {
    let mut styled = false;
    let mut h = Harness::builder()
        .with_size(size)
        .with_theme(Theme::Light)
        .build_ui_state(
            move |ui, w: &mut SearchWindow| {
                if !styled {
                    theme::apply(ui.ctx());
                    theme::visible_scroll_handles(ui.ctx());
                    styled = true;
                    ui.ctx().request_repaint();
                    return;
                }
                w.show(ui);
            },
            w,
        );
    settle(&mut h);
    h
}

const WIDE: [f32; 2] = [960.0, 720.0];
const NARROW: [f32; 2] = [380.0, 720.0];

fn settle(h: &mut Harness<'_, SearchWindow>) {
    h.run_steps(3);
}

/// Frames until `done`, which waits on another thread.
fn until(h: &mut Harness<'_, SearchWindow>, what: &str, done: impl Fn(&SearchWindow) -> bool) {
    for _ in 0..200 {
        settle(h);
        if done(h.state()) {
            settle(h);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("{what} never happened");
}

fn answered(h: &mut Harness<'_, SearchWindow>) {
    until(h, "the search", |w| !w.searching);
}

fn asked(asked: &Asked, h: &mut Harness<'_, SearchWindow>, want: &Ask) {
    until(h, &format!("{want:?}"), |_| {
        asked.lock().unwrap().contains(want)
    });
}

fn options<'h>(h: &'h Harness<'_, SearchWindow>, list: &str) -> Vec<Node<'h>> {
    h.query_all_by_role(Role::ListBoxOption)
        .filter(|n| {
            let mut up = n.accesskit_node().parent();
            while let Some(p) = up {
                if p.role() == Role::ListBox {
                    return p.label().as_deref() == Some(list);
                }
                up = p.parent();
            }
            false
        })
        .collect()
}

fn selected(h: &Harness<'_, SearchWindow>) -> Vec<String> {
    let chosen = h.state().chosen();
    chosen.iter().map(|f| f.name().to_owned()).collect()
}

fn show_the_action_bar(h: &mut Harness<'_, SearchWindow>) {
    options(h, "Text and documents")[0].click();
    settle(h);
}

/// The window drawing its own buttons, answered.
fn with_window_buttons(size: [f32; 2], name: &str) -> (Harness<'static, SearchWindow>, PathBuf) {
    let (mut w, _asked, dir) = window("camping", name);
    w.app_title_bar = true;
    let mut h = harness(w, size);
    answered(&mut h);
    (h, dir)
}

/// The margin the harness lays the window out inside.
fn harness_margin(h: &Harness<'_, SearchWindow>) -> f32 {
    let images = h.get_by_role_and_label(Role::CheckBox, "Images (2)");
    images.rect().left() - HEADER_INSET
}

const CONTROLS: [Role; 7] = [
    Role::Button,
    Role::CheckBox,
    Role::TextInput,
    Role::ComboBox,
    Role::ListBoxOption,
    Role::ScrollBar,
    Role::Link,
];

#[test]
fn the_query_from_the_command_line_is_searched_and_shown_by_kind() {
    let (w, asked, dir) = window("camping trip", "shown");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    assert_eq!(
        asked.lock().unwrap()[0],
        Ask::Search(0, "camping trip".into())
    );
    assert_eq!(h.root().accesskit_node().label().as_deref(), Some(TITLE));
    h.get_by_role_and_label(Role::Heading, "Images (2)");
    h.get_by_role_and_label(Role::Heading, "Text and documents (2)");
    let photos = options(&h, "Images");
    assert_eq!(photos.len(), 2);
    assert!(
        photos[0]
            .accesskit_node()
            .label()
            .unwrap()
            .starts_with("beach.png, in /")
    );
    let texts: Vec<String> = options(&h, "Text and documents")
        .iter()
        .map(|n| n.accesskit_node().label().unwrap_or_default())
        .collect();
    assert_eq!(
        texts,
        [
            "trip.md, line 12, in /srv/notes: Packed the tent and drove to the coast",
            "budget.pdf, page 3, in /srv/notes: Camping gear: 240 dollars",
        ]
    );
    until(&mut h, "the thumbnails decoded off the UI thread", |w| {
        w.results.iter().filter(|f| f.kind == Kind::Image).all(|f| {
            w.thumbs
                .shown
                .get(&f.path)
                .is_some_and(|t| matches!(t, Thumb::Ready(_)))
        })
    });
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_control_has_a_name_wide_or_narrow() {
    for size in [WIDE, NARROW] {
        let (w, _asked, dir) = window("camping", "names");
        let mut h = harness(w, size);
        answered(&mut h);
        show_the_action_bar(&mut h);
        let unnamed: Vec<String> = h
            .query_all_by(|node| {
                let focusable = node.data().supports_action(accesskit::Action::Focus);
                (focusable || CONTROLS.contains(&node.role())) && !node.is_hidden()
            })
            .filter(|node: &Node<'_>| {
                node.accesskit_node()
                    .label()
                    .is_none_or(|label| label.trim().is_empty())
            })
            .map(|node| format!("{node:?}"))
            .collect();
        assert!(unnamed.is_empty(), "{size:?}: unnamed {unnamed:#?}");
        h.get_by_role_and_label(Role::TextInput, "Search");
        for combo in ["Folder", "Modified", "File type"] {
            h.get_by_role_and_label(Role::ComboBox, combo);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn filters_narrow_by_kind_folder_date_and_type() {
    let (w, _asked, dir) = window("camping", "filters");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    let shown = |h: &Harness<'_, SearchWindow>| {
        h.state()
            .shown()
            .iter()
            .map(|f| f.name().to_owned())
            .collect::<Vec<_>>()
    };

    h.get_by_role_and_label(Role::CheckBox, "Images (2)")
        .click();
    settle(&mut h);
    assert!(h.query_by_role_and_label(Role::ListBox, "Images").is_none());
    assert_eq!(shown(&h), ["trip.md", "budget.pdf"]);
    h.get_by_role_and_label(Role::Button, "Clear filters")
        .click();
    settle(&mut h);
    assert_eq!(shown(&h).len(), 4);

    h.state_mut().filters.folder = Some("/srv/notes".into());
    settle(&mut h);
    assert_eq!(shown(&h), ["trip.md", "budget.pdf"]);
    h.state_mut().filters = Filters::default();

    h.state_mut().filters.modified = Modified::Week;
    settle(&mut h);
    assert_eq!(shown(&h), ["trip.md", "beach.png"]);
    h.state_mut().filters.modified = Modified::Year;
    settle(&mut h);
    assert_eq!(shown(&h), ["trip.md", "budget.pdf", "beach.png"]);
    h.state_mut().filters = Filters::default();

    h.state_mut().filters.extension = Some("pdf".into());
    settle(&mut h);
    assert_eq!(shown(&h), ["budget.pdf"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_filter_that_hides_everything_says_so_and_offers_clear_filters() {
    let (w, _asked, dir) = window("camping", "hidden");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    h.state_mut().filters.extension = Some("pdf".into());
    h.state_mut().filters.text = false;
    h.state_mut().filters.documents = false;
    settle(&mut h);
    h.get_by_label("No results match the filters.");
    h.get_by_role_and_label(Role::Button, "Clear filters");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_filter_menus_open_and_pick_from_the_keyboard() {
    let (w, _asked, dir) = window("camping", "menus");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    h.get_by_role_and_label(Role::ComboBox, "File type").click();
    settle(&mut h);
    h.get_by_role_and_label(Role::Button, "PDF (1)").click();
    settle(&mut h);
    assert_eq!(h.state().filters.extension.as_deref(), Some("pdf"));

    h.get_by_role_and_label(Role::ComboBox, "Folder").click();
    settle(&mut h);
    h.get_by_role_and_label(Role::Button, "/srv/photos").click();
    settle(&mut h);
    assert_eq!(h.state().filters.folder.as_deref(), Some("/srv/photos"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_with_a_recording_plays_it_and_still_opens_its_transcript() {
    let session = "/srv/t/2026-10-27-140512.vwsession";
    let asked_ = Asked::default();
    let fake = Fake {
        results: vec![found(
            session,
            Kind::Session,
            "It happens in March.",
            "second",
            72,
            1,
        )],
        asked: Arc::clone(&asked_),
        past: Vec::new(),
    };
    let mut w = SearchWindow::with("budget", fake);
    w.now = || NOW;
    let mut h = harness(w, WIDE);
    answered(&mut h);
    options(&h, "Text and documents")[0].click();
    settle(&mut h);
    let name = "2026-10-27-140512.vwsession";
    h.get_by_role_and_label(Role::Button, &format!("Play at 01:12 {name}"))
        .click();
    asked(&asked_, &mut h, &Ask::Play(session.into(), 72));
    h.get_by_role_and_label(Role::Button, &format!("Open transcript {name}"))
        .click();
    asked(&asked_, &mut h, &Ask::Open(session.into(), 0));
}

#[test]
fn media_sessions_and_code_have_filters_and_media_a_section_of_its_own() {
    let asked = Asked::default();
    let fake = Fake {
        results: vec![
            found("/srv/v/trip.mkv", Kind::Media, "", "second", 754, 1),
            found(
                "/srv/t/talk.vwsession",
                Kind::Session,
                "In March.",
                "",
                0,
                1,
            ),
            found("/srv/c/main.rs", Kind::Code, "fn main()", "line", 1, 1),
            found("/srv/p/beach.png", Kind::Image, "", "", 0, 1),
        ],
        asked: Arc::clone(&asked),
        past: Vec::new(),
    };
    let mut h = harness(SearchWindow::with("camping", fake), WIDE);
    answered(&mut h);
    h.get_by_role_and_label(Role::Heading, "Images (1)");
    h.get_by_role_and_label(Role::Heading, "Media (1)");
    let media = options(&h, "Media");
    assert_eq!(media.len(), 1);
    assert_eq!(
        media[0].accesskit_node().label().as_deref(),
        Some("trip.mkv, 12:34, in /srv/v")
    );
    assert_eq!(options(&h, "Text and documents").len(), 2);

    let shown = |h: &Harness<'_, SearchWindow>| {
        h.state()
            .shown()
            .iter()
            .map(|f| f.name().to_owned())
            .collect::<Vec<_>>()
    };
    for (chip, left) in [
        ("Media (1)", vec!["talk.vwsession", "main.rs", "beach.png"]),
        ("Sessions (1)", vec!["main.rs", "beach.png"]),
        ("Code (1)", vec!["beach.png"]),
    ] {
        h.get_by_role_and_label(Role::CheckBox, chip).click();
        settle(&mut h);
        assert_eq!(shown(&h), left, "{chip}");
    }
    assert!(h.query_by_role_and_label(Role::ListBox, "Media").is_none());
}

#[test]
fn the_window_buttons_sit_in_the_top_right_corner() {
    for size in [WIDE, NARROW] {
        let (h, dir) = with_window_buttons(size, "corner");
        let gap = vino_ui::window::BAR_GAP + harness_margin(&h);
        let close = h.get_by_role_and_label(Role::Button, "Close").rect();
        assert_eq!(close.top(), gap, "{size:?}");
        assert_eq!(close.right(), size[0] - gap, "{size:?}");
        for name in ["Minimise", "Maximise"] {
            let button = h.get_by_role_and_label(Role::Button, name).rect();
            assert_eq!(button.top(), gap, "{name} {size:?}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn the_filters_wrap_before_the_headers_inset_so_no_menu_is_squeezed_past_the_edge() {
    for size in [WIDE, NARROW] {
        let (h, dir) = with_window_buttons(size, "inset");
        let margin = harness_margin(&h);
        let clear_of = size[0] - margin - HEADER_INSET;
        for chip in h.query_all_by_role(Role::CheckBox) {
            assert!(chip.rect().right() <= clear_of, "{size:?}");
        }
        for combo in h.query_all_by_role(Role::ComboBox) {
            assert!(combo.rect().right() <= clear_of, "{size:?}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_media_result_names_the_time_it_plays_from() {
    let clip = found("/srv/v/trip.mkv", Kind::Media, "", "second", 754, 1);
    assert!(clip.timed());
    assert_eq!(clip.place(), "12:34");
    let long = found("/srv/v/film.mkv", Kind::Media, "", "second", 3723, 1);
    assert_eq!(long.place(), "1:02:03");
}

#[test]
fn the_start_of_a_media_file_is_a_place_as_line_0_never_is() {
    let start = found("/srv/v/trip.mkv", Kind::Media, "", "second", 0, 1);
    assert_eq!(start.place(), "00:00");
    let note = found("/srv/n/a.md", Kind::Text, "x", "line", 0, 1);
    assert!(!note.timed());
    assert_eq!(note.place(), "");
}

#[test]
fn a_selected_result_opens_at_its_match_its_folder_or_copies() {
    let (w, asked_, dir) = window("camping", "actions");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    options(&h, "Text and documents")[1].click();
    settle(&mut h);
    assert_eq!(selected(&h), ["budget.pdf"]);
    let selected = &options(&h, "Text and documents")[1];
    assert_eq!(selected.accesskit_node().is_selected(), Some(true));

    h.get_by_role_and_label(Role::Button, "Open at page 3 budget.pdf")
        .click();
    asked(
        &asked_,
        &mut h,
        &Ask::Open("/srv/notes/budget.pdf".into(), 3),
    );
    h.get_by_role_and_label(Role::Button, "Open folder budget.pdf")
        .click();
    asked(
        &asked_,
        &mut h,
        &Ask::OpenFolder("/srv/notes/budget.pdf".into()),
    );
    h.get_by_role_and_label(Role::Button, "Copy file budget.pdf")
        .click();
    asked(
        &asked_,
        &mut h,
        &Ask::Copy(vec!["/srv/notes/budget.pdf".into()]),
    );
    until(&mut h, "the copy notice", |w| {
        w.notice.as_ref().map(|(tone, msg)| (*tone, msg.as_str()))
            == Some((widgets::Tone::Info, "Copied budget.pdf"))
    });

    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_keyboard_reaches_the_results_and_opens_one() {
    let (w, asked_, dir) = window("camping", "keys");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    assert!(
        h.get_by_role_and_label(Role::TextInput, "Search")
            .is_focused(),
        "the search field has focus from the start"
    );
    h.key_press(Key::ArrowDown);
    settle(&mut h);
    let first = &options(&h, "Images")[0];
    assert!(first.is_focused());
    assert_eq!(selected(&h), ["beach.png"]);
    h.key_press(Key::ArrowRight);
    settle(&mut h);
    let dog = dir.join("dog.png").display().to_string();
    assert_eq!(
        selected(&h),
        ["dog.png"],
        "the arrows move about the grid, selecting as they go"
    );
    h.key_press(Key::Enter);
    asked(&asked_, &mut h, &Ask::Open(dog.clone(), 0));
    h.key_press(Key::Tab);
    settle(&mut h);
    assert_eq!(
        selected(&h),
        ["trip.md"],
        "Tab goes on to the list, selecting"
    );
    h.key_press(Key::Enter);
    asked(&asked_, &mut h, &Ask::Open("/srv/notes/trip.md".into(), 12));
    h.event(egui::Event::Copy);
    asked(
        &asked_,
        &mut h,
        &Ask::Copy(vec!["/srv/notes/trip.md".into()]),
    );
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    settle(&mut h);
    assert!(
        h.get_by_role_and_label(Role::TextInput, "Search")
            .is_focused(),
        "Ctrl+F goes back to the query"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ctrl_click_adds_a_result_or_takes_it_out_and_shift_click_selects_up_to_one() {
    let (w, _asked, dir) = window("camping", "several-clicks");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    options(&h, "Images")[1].click();
    settle(&mut h);
    options(&h, "Text and documents")[1].click_modifiers(Modifiers::COMMAND);
    settle(&mut h);
    assert_eq!(selected(&h), ["dog.png", "budget.pdf"]);
    options(&h, "Images")[1].click_modifiers(Modifiers::COMMAND);
    settle(&mut h);
    assert_eq!(selected(&h), ["budget.pdf"]);

    options(&h, "Images")[0].click_modifiers(Modifiers::SHIFT);
    settle(&mut h);
    assert_eq!(
        selected(&h),
        ["beach.png", "dog.png"],
        "from the last one Ctrl+clicked"
    );
    options(&h, "Text and documents")[0].click();
    settle(&mut h);
    options(&h, "Images")[0].click_modifiers(Modifiers::SHIFT);
    settle(&mut h);
    assert_eq!(
        selected(&h),
        ["beach.png", "dog.png", "trip.md"],
        "across the sections, in the order they are drawn"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shift_and_an_arrow_select_from_a_clicked_result_and_enter_opens_them_all() {
    let (w, asked_, dir) = window("camping", "several-keys");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    options(&h, "Text and documents")[0].click();
    settle(&mut h);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    settle(&mut h);
    assert_eq!(selected(&h), ["trip.md", "budget.pdf"]);
    h.key_press(Key::Enter);
    asked(&asked_, &mut h, &Ask::Open("/srv/notes/trip.md".into(), 12));
    asked(
        &asked_,
        &mut h,
        &Ask::Open("/srv/notes/budget.pdf".into(), 3),
    );
    assert_eq!(selected(&h), ["trip.md", "budget.pdf"]);
    h.key_press(Key::ArrowUp);
    settle(&mut h);
    assert_eq!(selected(&h), ["trip.md"], "an arrow alone selects one");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ctrl_a_selects_the_results_only_outside_the_search_field() {
    let (w, asked_, dir) = window("camping", "select-all");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    settle(&mut h);
    assert!(selected(&h).is_empty(), "the field has focus");
    h.key_press(Key::ArrowDown);
    settle(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    settle(&mut h);
    assert_eq!(selected(&h).len(), 4);
    h.event(egui::Event::Copy);
    let paths = h.state().order.clone();
    asked(&asked_, &mut h, &Ask::Copy(paths));
    until(&mut h, "the copy notice", |w| {
        w.notice
            .as_ref()
            .is_some_and(|(_, m)| m == "Copied 4 files")
    });
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tab_moves_through_several_selected_results_and_keeps_them() {
    let (w, _asked, dir) = window("camping", "several-tab");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    options(&h, "Images")[0].click();
    settle(&mut h);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    settle(&mut h);
    h.key_press(Key::Tab);
    settle(&mut h);
    assert!(options(&h, "Text and documents")[0].is_focused());
    assert_eq!(selected(&h), ["beach.png", "dog.png"]);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Space);
    settle(&mut h);
    assert_eq!(selected(&h), ["beach.png", "dog.png", "trip.md"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_selected_result_a_filter_hides_is_left_out() {
    let (w, asked_, dir) = window("camping", "several-hidden");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    options(&h, "Images")[0].click();
    settle(&mut h);
    options(&h, "Text and documents")[1].click_modifiers(Modifiers::SHIFT);
    settle(&mut h);
    assert!(has_button(&h, "Open 4 files"));
    h.state_mut().filters.images = false;
    settle(&mut h);
    press(&mut h, "Copy 2 files");
    let notes = ["/srv/notes/trip.md", "/srv/notes/budget.pdf"];
    asked(
        &asked_,
        &mut h,
        &Ask::Copy(notes.map(str::to_owned).to_vec()),
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// `n` notes, all selected.
fn notes_selected(n: usize) -> (Harness<'static, SearchWindow>, Asked) {
    let asked = Asked::default();
    let note = |i| found(&format!("/srv/{i:02}.md"), Kind::Text, "", "", 0, 1);
    let fake = Fake {
        results: (0..n).map(note).collect(),
        asked: Arc::clone(&asked),
        past: Vec::new(),
    };
    let mut h = harness(SearchWindow::with("notes", fake), WIDE);
    answered(&mut h);
    h.key_press(Key::ArrowDown);
    settle(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    settle(&mut h);
    assert_eq!(selected(&h).len(), n);
    (h, asked)
}

fn opened(asked: &Asked) -> usize {
    let asked = asked.lock().unwrap();
    asked.iter().filter(|a| matches!(a, Ask::Open(..))).count()
}

#[test]
fn ten_files_open_without_asking() {
    let (mut h, asked) = notes_selected(10);
    h.key_press(Key::Enter);
    until(&mut h, "opening", |_| opened(&asked) == 10);
    assert!(!has_button(&h, "Open 10"));
}

#[test]
fn eleven_files_open_once_confirmed() {
    let (mut h, asked) = notes_selected(11);
    h.key_press(Key::Enter);
    settle(&mut h);
    assert!(has_button(&h, "Open 11"));
    h.key_press(Key::Escape);
    settle(&mut h);
    assert!(!has_button(&h, "Open 11"), "Escape closes the question");
    assert_eq!(opened(&asked), 0);
    assert_eq!(selected(&h).len(), 11);

    h.key_press(Key::Enter);
    settle(&mut h);
    h.key_press(Key::Enter);
    until(&mut h, "opening", |_| opened(&asked) == 11);
    assert!(!has_button(&h, "Open 11"));
}

#[test]
fn typing_searches_once_it_pauses_and_errors_are_said() {
    let (w, asked_, dir) = window("", "typing");
    let mut h = harness(w, WIDE);
    h.get_by_label_contains("Describe a topic, snippet, or photo");
    h.get_by_role_and_label(Role::TextInput, "Search")
        .type_text("fail");
    h.step();
    assert!(h.state().typed_at.is_some());
    assert!(
        asked_.lock().unwrap().is_empty(),
        "nothing yet: the typing hasn't paused"
    );
    asked(&asked_, &mut h, &Ask::Search(0, "fail".into()));
    answered(&mut h);
    h.get_by_label("Search failed: the worker has stopped");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn clicking_an_example_searches_for_it() {
    let (w, asked_, dir) = window("", "example");
    let mut h = harness(w, WIDE);
    h.get_by_role_and_label(Role::Button, "files from this month")
        .click();
    settle(&mut h);
    asked(
        &asked_,
        &mut h,
        &Ask::Search(0, "files from this month".into()),
    );
    answered(&mut h);
    assert_eq!(h.state().query, "files from this month");
    h.get_by_role_and_label(Role::Heading, "Images (2)");
    assert!(
        h.query_by_label("\"boat insurance\"").is_none(),
        "the results take the examples' place"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_down_key_reaches_the_examples() {
    let (w, asked_, dir) = window("", "example-keys");
    let mut h = harness(w, WIDE);
    h.key_press(Key::ArrowDown);
    settle(&mut h);
    let first = "how do I renew my passport";
    assert!(h.get_by_role_and_label(Role::Button, first).is_focused());
    h.key_press(Key::Enter);
    settle(&mut h);
    asked(&asked_, &mut h, &Ask::Search(0, first.into()));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn emptying_the_box_goes_back_to_the_examples() {
    let (w, _asked, dir) = window("tent", "emptied");
    let mut h = harness(w, NARROW);
    answered(&mut h);
    show_the_action_bar(&mut h);
    let field = h.get_by_role_and_label(Role::TextInput, "Search");
    field.focus();
    settle(&mut h);
    for _ in 0.."tent".len() {
        h.key_press(Key::Backspace);
        h.key_press(Key::Delete);
    }
    settle(&mut h);
    assert_eq!(h.state().query, "");
    assert!(h.state().results.is_empty() && selected(&h).is_empty());
    h.get_by_role_and_label(Role::Button, "files from this month");
    std::fs::remove_dir_all(dir).unwrap();
}

fn chips(h: &Harness<'_, SearchWindow>) -> Vec<String> {
    h.query_all_by_role(Role::Button)
        .filter_map(|n| n.accesskit_node().label())
        .filter_map(|l| l.strip_prefix("Remove filter: ").map(str::to_owned))
        .collect()
}

#[test]
fn a_typed_filter_is_a_chip_that_takes_it_out_and_searches_again() {
    let (w, asked_, dir) = window("pdfs about tents over 5 mb", "chips");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    assert_eq!(chips(&h), ["pdfs", "over 5 mb"]);
    h.get_by_role_and_label(Role::Button, "Remove filter: pdfs")
        .click();
    settle(&mut h);
    asked(&asked_, &mut h, &Ask::Search(0, "tents over 5 mb".into()));
    answered(&mut h);
    assert_eq!(h.state().query, "tents over 5 mb");
    assert_eq!(chips(&h), ["over 5 mb"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn taking_out_the_only_words_empties_the_window() {
    let (w, _asked, dir) = window("over 5 mb", "chips-last");
    let mut h = harness(w, NARROW);
    answered(&mut h);
    h.get_by_role_and_label(Role::Button, "Remove filter: over 5 mb")
        .click();
    settle(&mut h);
    assert_eq!(h.state().query, "");
    assert!(chips(&h).is_empty() && h.state().results.is_empty());
    h.get_by_role_and_label(Role::Button, "files from this month");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_chip_is_off_while_something_else_is_typed() {
    let (w, _asked, dir) = window("tents over 5 mb", "chips-typing");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    let disabled = |h: &Harness<'_, SearchWindow>| {
        h.get_by_role_and_label(Role::Button, "Remove filter: over 5 mb")
            .accesskit_node()
            .is_disabled()
    };
    assert!(!disabled(&h));
    h.state_mut().query = "tents over 5 mb and poles".to_owned();
    settle(&mut h);
    assert!(disabled(&h));
    std::fs::remove_dir_all(dir).unwrap();
}

const LIKE_TRIP: &str = "Remove filter: similar to trip.md";

#[test]
fn finding_similar_files_replaces_the_search_and_its_chip_goes_back() {
    let (w, asked_, dir) = window("camping", "similar");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    show_the_action_bar(&mut h);
    press(&mut h, "Find similar trip.md");
    asked(
        &asked_,
        &mut h,
        &Ask::Similar(0, "/srv/notes/trip.md".into()),
    );
    answered(&mut h);
    assert_eq!(h.state().query, "");
    assert_eq!(options(&h, "Text and documents").len(), 1);
    assert!(!has_button(&h, "Save search"), "there is no query to save");

    press(&mut h, LIKE_TRIP);
    answered(&mut h);
    assert_eq!(h.state().query, "camping");
    assert_eq!(options(&h, "Text and documents").len(), 2);
    assert!(!has_button(&h, LIKE_TRIP));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn typing_a_search_leaves_the_similar_files() {
    let (mut w, asked_, dir) = window("", "similar-typed");
    w.find_similar("/srv/notes/trip.md".into());
    let mut h = harness(w, NARROW);
    answered(&mut h);
    assert!(has_button(&h, LIKE_TRIP));
    h.get_by_role_and_label(Role::TextInput, "Search")
        .type_text("tent");
    asked(&asked_, &mut h, &Ask::Search(0, "tent".into()));
    answered(&mut h);
    assert!(!has_button(&h, LIKE_TRIP));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn similar_files_are_not_remembered_as_a_search() {
    let (mut w, asked_, dir) = window("", "similar-remembered");
    w.find_similar("/srv/notes/trip.md".into());
    let mut h = harness(w, WIDE);
    answered(&mut h);
    show_the_action_bar(&mut h);
    press(&mut h, "Open folder budget.pdf");
    for _ in 0..100 {
        settle(&mut h);
    }
    assert!(remembered(&asked_).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_file_that_cannot_be_compared_says_why_and_retry_asks_again() {
    let (mut w, asked_, dir) = window("", "similar-fails");
    w.find_similar("/srv/notes/budget.pdf".into());
    let mut h = harness(w, WIDE);
    answered(&mut h);
    h.get_by_label("Search failed: nothing in the index to compare");
    assert!(
        has_button(&h, "Remove filter: similar to budget.pdf"),
        "the way back is still there"
    );
    asked_.lock().unwrap().clear();
    press(&mut h, "Retry");
    asked(
        &asked_,
        &mut h,
        &Ask::Similar(0, "/srv/notes/budget.pdf".into()),
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_action_fits_whatever_the_width() {
    for width in [380.0, 560.0, 620.0, 700.0, 780.0, 960.0] {
        let (w, _asked, dir) = window("camping", "actions-fit");
        let mut h = harness(w, [width, 720.0]);
        answered(&mut h);
        let call = found("/t/call.vwsession", Kind::Session, "", "second", 3700, 1);
        h.state_mut().selection.only(&call.path);
        h.state_mut().results.push(call);
        settle(&mut h);
        for name in [
            "Play at 1:01:40",
            "Open transcript",
            "Open folder",
            "Copy file",
            "Find similar",
        ] {
            let name = format!("{name} call.vwsession");
            let at = h.get_by_role_and_label(Role::Button, &name).rect();
            assert!(
                at.left() >= 0.0 && at.right() <= width,
                "{name} at {width}: {at:?}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn audio_and_video_have_no_similar_files_to_find() {
    let (w, _asked, dir) = window("camping", "similar-media");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    let clip = found("/srv/clip.mp4", Kind::Media, "", "second", 5, 1);
    h.state_mut().selection.only(&clip.path);
    h.state_mut().results.push(clip);
    settle(&mut h);
    assert!(has_button(&h, "Copy file clip.mp4"));
    assert!(!has_button(&h, "Find similar clip.mp4"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_file_found_by_name_is_listed_last_and_opens() {
    let (w, asked_, dir) = window("archive", "by-name");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    h.get_by_role_and_label(Role::Heading, "Other files (1)");
    let listed = &options(&h, "Other files")[0];
    assert_eq!(
        listed.accesskit_node().label().as_deref(),
        Some("archive.zip, in /srv/old")
    );
    listed.click();
    settle(&mut h);
    assert_eq!(h.state().order.last().unwrap(), "/srv/old/archive.zip");
    assert!(!has_button(&h, "Find similar archive.zip"));
    press(&mut h, "Open archive.zip");
    asked(
        &asked_,
        &mut h,
        &Ask::Open("/srv/old/archive.zip".into(), 0),
    );
    h.get_by_role_and_label(Role::CheckBox, "Other files (1)")
        .click();
    settle(&mut h);
    assert!(options(&h, "Other files").is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn other_files_have_a_filter_only_while_names_are_on() {
    let (w, _asked, dir) = window("camping", "name-filter");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    let filter = |h: &Harness<'_, SearchWindow>| {
        h.query_by_role_and_label(Role::CheckBox, "Other files (0)")
            .is_some()
    };
    assert!(!filter(&h));
    h.state_mut().formats.names.enabled = Some(true);
    settle(&mut h);
    assert!(filter(&h));
    std::fs::remove_dir_all(dir).unwrap();
}

fn has_button(h: &Harness<'_, SearchWindow>, name: &str) -> bool {
    h.query_by_role_and_label(Role::Button, name).is_some()
}

fn press(h: &mut Harness<'_, SearchWindow>, name: &str) {
    h.get_by_role_and_label(Role::Button, name).click();
    settle(h);
}

fn listed(h: &mut Harness<'_, SearchWindow>) {
    until(h, "the past searches", |w| !w.past.is_empty());
}

fn remembered(asked: &Asked) -> Vec<Ask> {
    let asked = asked.lock().unwrap();
    let kept = asked.iter().filter(|a| matches!(a, Ask::Remember(..)));
    kept.cloned().collect()
}

#[test]
fn a_past_search_runs_again_with_its_filters() {
    let saved = vec![
        past("tents", r#"{"text":false,"modified":"week"}"#, true),
        past("boats", "", false),
    ];
    for size in [WIDE, NARROW] {
        let (w, asked_, dir) = window_with("", "past", saved.clone());
        let mut h = harness(w, size);
        listed(&mut h);
        h.get_by_role_and_label(Role::Heading, "Saved searches");
        h.get_by_role_and_label(Role::Heading, "Recent searches");
        assert!(has_button(&h, "files from this month"), "examples stay");
        press(
            &mut h,
            "tents, Images, Documents, Code, Sessions, Media, Past week",
        );
        asked(&asked_, &mut h, &Ask::Search(0, "tents".into()));
        answered(&mut h);
        assert_eq!(h.state().query, "tents");
        assert!(!h.state().filters.text);
        assert_eq!(h.state().filters.modified, Modified::Week);
        assert!(has_button(&h, "Saved"), "{size:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn up_or_down_in_an_empty_box_reaches_the_first_past_search() {
    for key in [Key::ArrowUp, Key::ArrowDown] {
        let (w, asked_, dir) = window_with("", "past-keys", vec![past("boats", "", false)]);
        let mut h = harness(w, WIDE);
        listed(&mut h);
        h.key_press(key);
        settle(&mut h);
        assert!(
            h.get_by_role_and_label(Role::Button, "boats").is_focused(),
            "{key:?}"
        );
        h.key_press(Key::Enter);
        settle(&mut h);
        asked(&asked_, &mut h, &Ask::Search(0, "boats".into()));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn a_past_search_is_saved_and_removed_from_the_keyboard() {
    let searches = vec![past("boats", "", false), past("tents", "", false)];
    let (w, _asked, dir) = window_with("", "past-edit", searches);
    let mut h = harness(w, WIDE);
    listed(&mut h);
    h.key_press(Key::ArrowDown);
    settle(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    until(&mut h, "the save", |w| w.past[0].saved);
    h.get_by_role_and_label(Role::Button, "boats").focus();
    settle(&mut h);
    h.key_press_modifiers(Modifiers::SHIFT, Key::Delete);
    until(&mut h, "the removal", |w| w.past.len() == 1);
    assert_eq!(h.state().past[0].query, "tents");
    press(&mut h, "Remove tents");
    until(&mut h, "the other removal", |w| w.past.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn typing_goes_on_from_the_end_of_a_search_that_was_clicked() {
    for (typed, clicked, filled) in [
        ("", "café boats", "café boats"),
        ("", "files from this month", "files from this month"),
        (
            "pdfs about tents over 5 mb",
            "Remove filter: pdfs",
            "tents over 5 mb",
        ),
    ] {
        let searches = vec![past("café boats", "", false)];
        let (w, _asked, dir) = window_with(typed, "caret", searches);
        let mut h = harness(w, WIDE);
        listed(&mut h);
        answered(&mut h);
        press(&mut h, clicked);
        h.get_by_role_and_label(Role::TextInput, "Search")
            .type_text(" more");
        settle(&mut h);
        assert_eq!(h.state().query, format!("{filled} more"), "{clicked}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn only_a_few_recent_searches_show_until_asked_for_more() {
    let many = (0..past::FEW + 3)
        .map(|i| past(&format!("search {i}"), "", false))
        .collect();
    let (w, _asked, dir) = window_with("", "past-many", many);
    let mut h = harness(w, WIDE);
    listed(&mut h);
    assert!(has_button(&h, "search 4") && !has_button(&h, "search 5"));
    press(&mut h, "Show 3 more");
    assert!(has_button(&h, "search 7"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_search_is_saved_with_its_filters_and_unsaved() {
    let (w, _asked, dir) = window("camping", "save");
    let mut h = harness(w, WIDE);
    answered(&mut h);
    h.state_mut().filters.images = false;
    settle(&mut h);
    press(&mut h, "Save search");
    until(&mut h, "the save", |w| w.is_saved());
    let kept = past("camping", r#"{"images":false,"names":true}"#, true);
    assert_eq!(h.state().past, [kept]);
    h.state_mut().filters.images = true;
    settle(&mut h);
    assert!(
        has_button(&h, "Save search"),
        "other filters are not the saved search"
    );
    h.state_mut().filters.images = false;
    h.key_press_modifiers(Modifiers::COMMAND, Key::D);
    until(&mut h, "the unsave", |w| !w.past[0].saved);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_search_is_remembered_once_it_stands_or_is_used() {
    let (w, asked_, dir) = window("", "stands");
    let mut h = harness(w, WIDE);
    h.state_mut().query = "camping".into();
    h.state_mut().search();
    while h.state().searching {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.step();
    }
    h.run_steps((STANDS / 2.0 / f64::from(h.ctx.input(|i| i.predicted_dt))) as usize);
    assert!(remembered(&asked_).is_empty(), "too soon");
    let camping = Ask::Remember("camping".into(), String::new());
    asked(&asked_, &mut h, &camping);

    h.state_mut().query = "boats".into();
    h.state_mut().search();
    answered(&mut h);
    show_the_action_bar(&mut h);
    press(&mut h, "Open at line 12 trip.md");
    let boats = Ask::Remember("boats".into(), String::new());
    asked(&asked_, &mut h, &boats);
    for _ in 0..100 {
        settle(&mut h);
    }
    assert_eq!(remembered(&asked_), [camping, boats], "once each");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_search_that_found_nothing_is_not_remembered() {
    let asked_ = Asked::default();
    let fake = Fake {
        results: Vec::new(),
        asked: Arc::clone(&asked_),
        past: Vec::new(),
    };
    let mut h = harness(SearchWindow::with("camping", fake), WIDE);
    answered(&mut h);
    for _ in 0..100 {
        settle(&mut h);
    }
    assert!(remembered(&asked_).is_empty());
}

fn finding_nothing(query: &str) -> Harness<'static, SearchWindow> {
    let fake = Fake {
        results: Vec::new(),
        asked: Asked::default(),
        past: Vec::new(),
    };
    let mut h = harness(SearchWindow::with(query, fake), WIDE);
    answered(&mut h);
    h
}

#[test]
fn a_search_for_a_kind_that_is_off_says_so_until_it_is_on() {
    let mut h = finding_nothing("videos over 1 gb");
    h.get_by_label_contains("Audio and video aren't indexed.");
    h.state_mut().formats.media.enabled = Some(true);
    settle(&mut h);
    h.get_by_label("No results found for “videos over 1 gb”.");
}

#[test]
fn a_search_for_any_kind_blames_none() {
    let h = finding_nothing("tents");
    h.get_by_label("No results found for “tents”.");
}

#[test]
fn an_older_answer_never_replaces_a_newer_one() {
    let (mut w, _asked, dir) = window("", "stale");
    w.asked = 2;
    w.searching = true;
    w.link.shared.lock().unwrap().results = Some((1, Ok(Answer::default())));
    w.take_answers();
    assert!(w.searching, "the answer to search 1 was taken for search 2");
    std::fs::remove_dir_all(dir).unwrap();
}
