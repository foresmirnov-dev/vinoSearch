//! The wording understood, and what it filters.

use super::conditions::End;
use super::*;
use std::path::PathBuf;

/// 2026-12-27 12:00 UTC.
const NOW: i64 = 1_798_372_800;
const DAY_SECONDS: i64 = 24 * 3600;
const OVER_5_MB: Condition = Condition::Size(Side::Over, 5_000_000);

fn parse(q: &str) -> Query {
    parse_at(q, NOW)
}

fn parse_at(q: &str, now: i64) -> Query {
    Query::parse_at(q, now, &Indexed::default())
}

fn indexed_folders<const N: usize>(paths: [PathBuf; N]) -> Indexed {
    Indexed {
        folders: Folders::new(paths),
        ..Indexed::default()
    }
}

fn pdf() -> Condition {
    Condition::Type(FileType::Pdf)
}

fn check(q: &str, text: &str, conditions: &[Condition]) {
    let got = parse(q);
    assert_eq!(
        (got.text.as_str(), got.filter.0.as_slice()),
        (text, conditions),
        "{q}"
    );
}

fn searched_as_typed(q: &str) {
    check(q, q, &[]);
    assert!(parse(q).taken.is_empty(), "{q}");
}

#[test]
fn a_query_of_filters_has_nothing_left_to_search_for() {
    let last_week = Condition::Since(NOW - 7 * DAY_SECONDS);
    check(
        "pdfs from last week over 5 mb",
        "",
        &[pdf(), last_week, OVER_5_MB],
    );
    let long = Condition::Length(Side::Over, 600.0);
    let videos = Condition::Type(FileType::Video);
    check("videos longer than 10 minutes", "", &[videos, long]);
    for q in ["above 5mb", "files over 5 MB", "larger than 5 megabytes"] {
        check(q, "", &[OVER_5_MB]);
    }
    assert!(parse("pdfs").lists_files());
    assert!(!parse("invoices from last week").lists_files());
}

#[test]
fn the_rest_of_the_query_is_what_is_searched_for() {
    let big_pdfs = [pdf(), OVER_5_MB];
    check("pdfs about the lease over 5 mb", "the lease", &big_pdfs);
    check("PDFs over 5 mb about the Lease", "the Lease", &big_pdfs);
    check("pdf files lease over 5mb", "lease", &big_pdfs);
    check(
        "photos of a boat",
        "a boat",
        &[Condition::Type(FileType::Image)],
    );
    let last_week = Condition::Since(NOW - 7 * DAY_SECONDS);
    check("invoices from last week", "invoices", &[last_week]);
}

#[test]
fn wording_that_is_not_about_the_file_is_left_alone() {
    for q in [
        "how to compress a pdf",
        "how to upload files over 5 mb",
        "notes from last week's meeting",
        "recipes under 30 minutes",
        "what changed yesterday",
        "meeting yesterday",
        "revenue in the last 3 months",
        "sunset over the sea",
        "files about tax",
        "files",
        "photos of",
        "over 5",
        "over -5 mb",
        "over inf mb",
    ] {
        searched_as_typed(q);
    }
}

#[test]
fn a_negated_condition_is_not_applied_backwards() {
    for q in [
        "images not from last week",
        "pdfs not over 5 mb",
        "invoices no larger than 5 mb",
    ] {
        searched_as_typed(q);
    }
}

fn named(word: &str) -> Condition {
    Condition::Named(word.to_owned())
}

#[test]
fn a_type_or_a_name_can_be_left_out() {
    let images = Condition::Type(FileType::Image);
    let no_screenshots = [images, Condition::Screenshot.not()];
    check("images not screenshots", "", &no_screenshots);
    check(
        "photos of a boat but not screenshots",
        "a boat",
        &no_screenshots,
    );
    check(
        "pdfs except invoices",
        "",
        &[pdf(), named("invoices").not()],
    );
    for q in [
        "pdfs except invoices and receipts",
        "pdfs excluding invoices, receipts",
        "pdfs not invoices, or receipts",
    ] {
        check(
            q,
            "",
            &[pdf(), named("invoices").not(), named("receipts").not()],
        );
    }
    let not_videos = Condition::Type(FileType::Video).not();
    check("files except videos", "", &[not_videos]);
}

#[test]
fn an_exclusion_goes_before_or_after_other_filters() {
    let no_invoices = named("invoices").not();
    for q in [
        "pdfs about tax over 5 mb except invoices",
        "pdfs over 5 mb about tax except invoices",
    ] {
        check(q, "tax", &[pdf(), OVER_5_MB, no_invoices.clone()]);
    }
    let after = "pdfs about tax except invoices over 5 mb";
    check(after, "tax", &[pdf(), no_invoices, OVER_5_MB]);
}

#[test]
fn not_before_anything_but_a_plural_excludes_nothing() {
    for q in ["images not loading", "videos not playing", "pdfs not found"] {
        searched_as_typed(q);
    }
}

#[test]
fn wording_that_names_no_single_word_excludes_nothing() {
    for q in [
        "pdfs except bank statements",
        "pdfs except",
        "pdfs except invoices and",
        "pdfs except and invoices",
        "pdfs \"except invoices\"",
        "notes not invoices",
        "everything except invoices",
    ] {
        searched_as_typed(q);
    }
}

fn holds(condition: &Condition, path: &str) -> bool {
    let path = Path::new(path);
    condition.on_path(path, Some(listed_kind(path))).unwrap()
}

#[test]
fn a_name_is_matched_by_whole_words_singular_or_plural() {
    for name in [
        "invoice-12.pdf",
        "Invoices.pdf",
        "TaxInvoice_2026.pdf",
        "march invoice.pdf",
    ] {
        assert!(holds(&named("invoices"), name), "{name}");
    }
    assert!(!holds(&named("invoices"), "/invoices/lease.pdf"));
    assert!(!holds(&named("cats"), "/concatenate.pdf"));
    assert!(holds(&named("taxes"), "/tax 2025.pdf"));
    assert!(holds(&named("copies"), "/lease copy.pdf"));
}

#[test]
fn a_screenshot_goes_by_its_name_or_folder() {
    for path in [
        "/p/Screenshot_20261227_101500.png",
        "/p/Screenshot From 2026-12-27 10-15-00.png",
        "/p/Screen Shot 2026-12-27.png",
        "/p/Screenshots/a.png",
    ] {
        assert!(holds(&Condition::Screenshot, path), "{path}");
    }
    assert!(!holds(&Condition::Screenshot, "/p/screen.png"));
}

#[test]
fn quoted_text_is_never_a_filter() {
    for q in [
        "\"over 5 mb\"",
        "\"lease over 5 mb",
        "\"pdfs over 5 mb\"",
        "pdfs \"over 5 mb\"",
    ] {
        searched_as_typed(q);
    }
}

#[test]
fn a_filter_after_a_quoted_part_still_counts() {
    let got = parse("\"the lease\" over 5 mb");
    assert_eq!(got.text, "\"the lease\"");
    assert_eq!(got.filter.0, [OVER_5_MB]);
}

/// The query after `code:`, what is searched for, and its filters besides
/// being code.
fn check_code(q: &str, text: &str, conditions: &[Condition]) {
    let got = Query::parse_at(
        &format!("code: {q}"),
        NOW,
        &indexed_folders(["/h/backend".into(), "/h/rust".into()]),
    );
    assert_eq!(got.kinds, [Kind::Code]);
    let mut expected = conditions.to_vec();
    if !expected.is_empty() {
        expected.insert(0, Condition::Type(FileType::Code));
    }
    assert_eq!((got.text.as_str(), got.filter.0), (text, expected), "{q}");
}

const PYTHON: Condition = Condition::Language(&["py", "pyi"]);
const RUST: Condition = Condition::Language(&["rs"]);

#[test]
fn code_can_be_in_a_language() {
    check_code("retry a download in python", "retry a download", &[PYTHON]);
    check_code("retry written in Python", "retry", &[PYTHON]);
    check_code("how do I retry in python?", "how do I retry", &[PYTHON]);
    check_code("python function to retry", "function to retry", &[PYTHON]);
    check_code("in python", "", &[PYTHON]);
    let c = Condition::Language(&["c", "h"]);
    check_code("parse ini in c", "parse ini", std::slice::from_ref(&c));
    check_code("c function to parse ini", "function to parse ini", &[c]);
}

#[test]
fn code_can_be_filtered_by_date_and_folder() {
    let last_week = Condition::Since(NOW - 7 * DAY_SECONDS);
    let backend = under(&["/h/backend"]);
    check_code(
        "parse config from last week",
        "parse config",
        std::slice::from_ref(&last_week),
    );
    check_code("retry in backend", "retry", std::slice::from_ref(&backend));
    check_code(
        "retry in rust in backend from last week",
        "retry",
        &[RUST, backend, last_week],
    );
}

#[test]
fn a_language_goes_before_a_folder_of_its_name() {
    check_code("retry in rust", "retry", &[RUST]);
}

#[test]
fn what_code_does_is_not_a_filter() {
    for q in [
        "files over 5 mb",
        "reject uploads over 5 mb",
        "delete rows older than 30 days",
        "how to list files from last week",
        "images not screenshots",
    ] {
        check_code(q, q, &[]);
    }
}

#[test]
fn a_language_name_used_as_a_word_is_not_a_filter() {
    for q in [
        "go to definition",
        "r squared",
        "swift bank transfer",
        "retry python",
        "retry not in python",
        "\"in python\"",
        "in python or rust",
    ] {
        check_code(q, q, &[]);
    }
}

#[test]
fn a_language_is_only_a_filter_for_code() {
    searched_as_typed("retry a download in python");
}

#[test]
fn every_extension_of_code_is_in_a_language() {
    use crate::index::code::EXTENSIONS;
    const BUILD_FILES: &[&str] = &["cmake", "mk"];
    let named = vocabulary::LANGUAGES.iter().flat_map(|l| l.extensions);
    let named: Vec<&str> = named.copied().collect();
    for e in EXTENSIONS.iter().filter(|e| !BUILD_FILES.contains(e)) {
        assert!(named.contains(e), "{e} is in no language");
    }
    for e in named {
        assert!(EXTENSIONS.contains(&e), "{e} is not indexed as code");
    }
}

#[test]
fn two_bounds_make_a_range() {
    let size = |side, bytes| Condition::Size(side, bytes);
    check(
        "pdfs over 1.5 mb and under 2 gb",
        "",
        &[
            pdf(),
            size(Side::Over, 1_500_000),
            size(Side::Under, 2_000_000_000),
        ],
    );
    check(
        "lease over 1 mb and under 3 mb",
        "lease",
        &[size(Side::Over, 1_000_000), size(Side::Under, 3_000_000)],
    );
}

#[test]
fn over_ten_minutes_is_a_length_only_for_audio_and_video() {
    let videos = Condition::Type(FileType::Video);
    let long = Condition::Length(Side::Over, 600.0);
    check("videos over 10 minutes", "", &[videos, long]);
    searched_as_typed("walks over 10 minutes");
}

#[test]
fn last_week_is_the_last_seven_days() {
    assert_eq!(
        parse("pdfs from the last 7 days").filter,
        parse("pdfs from last week").filter
    );
}

fn parse_with_cameras(q: &str) -> Query {
    let indexed = Indexed {
        cameras: vec!["apple iphone 15 pro".into(), "sony ilce 7m3".into()],
        ..Indexed::default()
    };
    Query::parse_at(q, NOW, &indexed)
}

fn check_photos(q: &str, text: &str, conditions: &[Condition]) {
    let got = parse_with_cameras(q);
    let photos = std::iter::once(Condition::Type(FileType::Image));
    let conditions: Vec<_> = photos.chain(conditions.iter().cloned()).collect();
    assert_eq!((got.text.as_str(), got.filter.0), (text, conditions), "{q}");
}

fn taken_in_june_2024() -> [Condition; 2] {
    let june = parse("invoices from june 2024").filter.0;
    let [Condition::Since(from), Condition::Before(to)] = june[..] else {
        panic!("a month is a range");
    };
    [
        Condition::Taken(End::Since, from),
        Condition::Taken(End::Before, to),
    ]
}

#[test]
fn photos_go_by_the_camera_and_when_they_were_taken() {
    let camera = |words: &str| Condition::Camera(words.to_owned());
    check_photos("photos taken with iphone", "", &[camera("iphone")]);
    let iphone_15 = [camera("iphone 15")];
    check_photos(
        "photos of a boat taken with my iPhone 15",
        "a boat",
        &iphone_15,
    );
    let sony = [camera("sony ilce 7m3")];
    check_photos("pictures shot on a Sony ILCE-7M3", "", &sony);
    let june = taken_in_june_2024();
    check_photos("photos taken in june 2024", "", &june);
    let both = [&[camera("iphone")][..], &june].concat();
    check_photos("photos taken with my iphone in june 2024", "", &both);
    let last_week = Condition::Taken(End::Since, NOW - 7 * DAY_SECONDS);
    check_photos("photos of a boat taken last week", "a boat", &[last_week]);
}

#[test]
fn a_camera_no_photo_was_taken_with_is_searched_for() {
    for q in [
        "photos taken with grandma",
        "photos taken with phone",
        "photos taken with",
    ] {
        assert!(parse_with_cameras(q).taken.is_empty(), "{q}");
    }
}

#[test]
fn taken_is_only_about_photos() {
    for q in [
        "decisions taken in june 2024",
        "notes taken with iphone",
        "files taken with iphone",
    ] {
        assert!(parse_with_cameras(q).taken.is_empty(), "{q}");
    }
}

#[test]
fn megapixels_are_width_times_height() {
    let over_12 = Condition::Pixels(Side::Over, 12_000_000);
    for q in ["photos over 12 megapixels", "images larger than 12mp"] {
        let photos = Condition::Type(FileType::Image);
        check(q, "", &[photos, over_12.clone()]);
    }
}

#[test]
fn modified_is_not_when_a_photo_was_taken() {
    let last_week = NOW - 7 * DAY_SECONDS;
    let photos = Condition::Type(FileType::Image);
    let dated = Condition::Since(last_week);
    check("photos from last week", "", &[photos.clone(), dated]);
    let modified = Condition::Modified(End::Since, last_week);
    check("photos modified last week", "", &[photos, modified]);
}

fn since(q: &str) -> i64 {
    match parse(q).filter.0.as_slice() {
        [Condition::Type(_), Condition::Since(t)] => *t,
        other => panic!("{q}: {other:?}"),
    }
}

#[test]
fn yesterday_ends_at_midnight_unless_it_is_since_yesterday() {
    let today = since("pdfs from today");
    let yesterday = since("pdfs since yesterday");
    let hours = (today - yesterday) / 3600;
    assert!(
        (23..=25).contains(&hours),
        "{hours} h, a clock change apart"
    );
    let one_day = [pdf(), Condition::Since(yesterday), Condition::Before(today)];
    check("pdfs from yesterday", "", &one_day);
}

#[test]
fn calendar_periods_start_at_or_before_today() {
    let today = since("pdfs from today");
    assert!(today <= NOW && NOW - today < 25 * 3600);
    let week = since("pdfs from this week");
    assert!(week <= today && today - week < 7 * DAY_SECONDS);
    assert!(since("pdfs from this month") <= today);
    assert!(since("pdfs from this year") <= since("pdfs from this month"));
}

#[test]
fn older_than_is_an_upper_bound() {
    let year_ago = Condition::Before(NOW - 365 * DAY_SECONDS);
    check("pdfs older than a year", "", &[pdf(), year_ago]);
}

/// The local year, month and day `at` is midnight of.
fn midnight_of(at: i64) -> (i32, i32, i32) {
    let t = dates::local(at);
    assert_eq!((t.tm_hour, t.tm_min, t.tm_sec), (0, 0, 0));
    (t.tm_year + 1900, t.tm_mon + 1, t.tm_mday)
}

/// The first of a month.
type Month = (i32, i32);

/// `q` searches for `text` in files modified from the first of `since` to
/// before the first of `before`.
fn dated_at(now: i64, q: &str, text: &str, since: Option<Month>, before: Option<Month>) {
    let got = parse_at(q, now);
    let (mut from, mut to) = (None, None);
    for c in &got.filter.0 {
        match c {
            Condition::Since(t) | Condition::Modified(End::Since, t) => {
                from = Some(midnight_of(*t))
            }
            Condition::Before(t) | Condition::Modified(End::Before, t) => {
                to = Some(midnight_of(*t))
            }
            Condition::Type(_) => {}
            other => panic!("{q}: {other:?}"),
        }
    }
    let first = |m: Option<Month>| m.map(|(year, month)| (year, month, 1));
    assert_eq!(
        (got.text.as_str(), from, to),
        (text, first(since), first(before)),
        "{q}"
    );
}

fn dated(q: &str, text: &str, since: Option<Month>, before: Option<Month>) {
    dated_at(NOW, q, text, since, before);
}

#[test]
fn a_month_or_a_year_is_the_whole_of_it() {
    let march = (Some((2024, 3)), Some((2024, 4)));
    for q in [
        "invoices from march 2024",
        "invoices from Mar 2024",
        "invoices from March, 2024",
        "invoices modified in march 2024",
    ] {
        dated(q, "invoices", march.0, march.1);
    }
    dated("pdfs from march 2024 about tax", "tax", march.0, march.1);
    dated("pdfs from 2024", "", Some((2024, 1)), Some((2025, 1)));
    dated(
        "notes from december 2025",
        "notes",
        Some((2025, 12)),
        Some((2026, 1)),
    );
}

#[test]
fn since_has_no_end_and_before_has_no_start() {
    dated("notes since march 2024", "notes", Some((2024, 3)), None);
    dated("pdfs before 2023", "", None, Some((2023, 1)));
    dated("pdfs modified before june 2023", "", None, Some((2023, 6)));
}

#[test]
fn a_range_includes_both_its_ends() {
    let spring = (Some((2023, 3)), Some((2023, 7)));
    dated(
        "notes between march and june 2023",
        "notes",
        spring.0,
        spring.1,
    );
    dated("notes from march to june 2023", "notes", spring.0, spring.1);
    for q in [
        "pdfs between march 2019 and june 2021",
        "pdfs modified between march 2019 and june 2021",
    ] {
        dated(q, "", Some((2019, 3)), Some((2021, 7)));
    }
    dated(
        "pdfs from 2019 to 2021",
        "",
        Some((2019, 1)),
        Some((2022, 1)),
    );
}

#[test]
fn a_range_takes_a_missing_year_from_its_other_end() {
    let winter = (Some((2022, 11)), Some((2023, 2)));
    for q in [
        "notes between november and january 2023",
        "notes between november 2022 and january",
    ] {
        dated(q, "notes", winter.0, winter.1);
    }
}

#[test]
fn a_month_with_no_year_is_the_latest_one_to_have_started() {
    const MID_FEBRUARY: i64 = NOW + 50 * DAY_SECONDS;
    let q = "notes from december";
    dated(q, "notes", Some((2026, 12)), Some((2027, 1)));
    dated_at(MID_FEBRUARY, q, "notes", Some((2026, 12)), Some((2027, 1)));
    dated("notes since march", "notes", Some((2026, 3)), None);
    dated_at(
        MID_FEBRUARY,
        "notes since march",
        "notes",
        Some((2026, 3)),
        None,
    );
    dated_at(
        MID_FEBRUARY,
        "notes between january and march",
        "notes",
        Some((2027, 1)),
        Some((2027, 4)),
    );
}

#[test]
fn a_year_or_month_without_its_preposition_is_not_a_filter() {
    for q in [
        "revenue in 2024",
        "tickets for 2000 people",
        "taxes 2024",
        "rules changed 2024",
        "march 2024",
        "steps we may take",
        "letters from jan",
    ] {
        searched_as_typed(q);
    }
}

#[test]
fn a_year_no_file_could_be_from_is_not_a_filter() {
    for q in [
        "cars before 1950",
        "targets from 2030",
        "roadmap between 2024 and 2030",
        "scores from 20245",
        "notes between 2021 and 2019",
    ] {
        searched_as_typed(q);
    }
}

#[test]
fn a_date_that_goes_on_is_not_cut_short() {
    for q in [
        "pdfs from 2022 or 2023",
        "pdfs from march 5",
        "pdfs from march 5 2024",
        "pdfs not from march",
    ] {
        searched_as_typed(q);
    }
}

/// With the folders `Downloads`, `Tax 2026`, `work`, `rust` and two `notes`.
fn in_folders(q: &str) -> (String, Vec<Condition>) {
    let folders = [
        "/h/Downloads",
        "/h/Tax 2026",
        "/h/work",
        "/h/rust",
        "/h/notes",
        "/m/Notes",
    ];
    let got = Query::parse_at(q, NOW, &indexed_folders(folders.map(Into::into)));
    (got.text, got.filter.0)
}

fn under(paths: &[&str]) -> Condition {
    Condition::In(paths.iter().map(Into::into).collect())
}

#[test]
fn a_folder_is_named_at_the_end_or_among_other_filters() {
    let downloads = under(&["/h/Downloads"]);
    let last_week = Condition::Since(NOW - 7 * DAY_SECONDS);
    for (q, text, conditions) in [
        ("invoices in Downloads", "invoices", vec![downloads.clone()]),
        ("invoices in downloads", "invoices", vec![downloads.clone()]),
        (
            "pdfs in Downloads over 5 mb",
            "",
            vec![pdf(), downloads.clone(), OVER_5_MB],
        ),
        (
            "pdfs over 5 mb in Downloads",
            "",
            vec![pdf(), OVER_5_MB, downloads.clone()],
        ),
        (
            "pdfs in Downloads about tax from last week",
            "tax",
            vec![pdf(), downloads, last_week],
        ),
        ("lease in tax 2026", "lease", vec![under(&["/h/Tax 2026"])]),
    ] {
        assert_eq!(in_folders(q), (text.to_owned(), conditions), "{q}");
    }
}

#[test]
fn folders_that_share_a_name_are_all_searched() {
    let both = under(&["/h/notes", "/m/Notes"]);
    assert_eq!(in_folders("lease in notes"), ("lease".into(), vec![both]));
}

#[test]
fn in_before_anything_but_a_folder_is_not_a_filter() {
    for q in [
        "borrow checker in go",
        "\"in Downloads\"",
        "\"lease in Downloads\"",
        "pdfs not in Downloads",
        "how to sort a list in rust",
        "Downloads",
    ] {
        assert_eq!(in_folders(q), (q.to_owned(), vec![]), "{q}");
    }
    searched_as_typed("invoices in Downloads");
}

#[test]
fn a_folder_that_goes_on_is_not_a_folder() {
    for q in ["pdfs in work order format", "pdfs in work or Downloads"] {
        assert_eq!(in_folders(q), (q.to_owned(), vec![]), "{q}");
    }
}

#[test]
fn a_folder_holds_what_is_anywhere_in_it() {
    let tax = under(&["/h/tax"]);
    assert!(holds(&tax, "/h/tax/2024/a.pdf"));
    assert!(!holds(&tax, "/h/tax-old/a.pdf"));
}

/// Each filter in `q`, and the query without it.
#[test]
fn a_query_for_one_kind_of_file_says_which() {
    for (q, kind) in [
        ("videos over 1 gb", "media"),
        ("audio files about tents", "media"),
        ("longer than 10 minutes", "media"),
        ("photos of a boat", "image"),
        ("pdfs about tax", "document"),
        ("spreadsheets from last week", "document"),
        ("code: retry a download", "code"),
        ("code: retry in python", "code"),
    ] {
        assert_eq!(parse(q).only_kind(), Some(kind), "{q}");
    }
}

#[test]
fn a_query_for_more_than_one_kind_of_file_names_none() {
    for q in [
        "a boat",
        "files over 5 mb",
        "documents about tax",
        "files except videos",
        "how to compress a pdf",
        "\"videos over 1 gb\"",
    ] {
        assert_eq!(parse(q).only_kind(), None, "{q}");
    }
}

fn removable(q: &str) -> Vec<(String, String)> {
    let folders = indexed_folders(["/h/Downloads".into()]);
    Query::removable_at(q, NOW, &folders)
}

fn check_removal(q: &str, expected: &[(&str, &str)]) {
    let got = removable(q);
    let got: Vec<_> = got.iter().map(|(f, q)| (f.as_str(), q.as_str())).collect();
    assert_eq!(got, expected, "{q}");
}

#[test]
fn a_filter_is_removed_with_the_word_that_joined_it() {
    check_removal(
        "lease over 1 mb and under 3 mb",
        &[
            ("over 1 mb", "lease under 3 mb"),
            ("under 3 mb", "lease over 1 mb"),
        ],
    );
    check_removal("lease in Downloads", &[("in Downloads", "lease")]);
    check_removal("files over 5 mb about tax", &[("over 5 mb", "tax")]);
}

#[test]
fn removing_a_type_leaves_filters_that_still_count() {
    check_removal(
        "photos of a boat over 5 mb",
        &[
            ("photos", "a boat over 5 mb"),
            ("over 5 mb", "photos of a boat"),
        ],
    );
    check_removal(
        "pdfs over 5 mb about tax",
        &[
            ("pdfs", "files over 5 mb about tax"),
            ("over 5 mb", "pdfs about tax"),
        ],
    );
    check_removal(
        "pdfs except invoices",
        &[
            ("pdfs", "files except invoices"),
            ("except invoices", "pdfs"),
        ],
    );
}

#[test]
fn a_type_left_alone_with_words_to_search_for_still_counts() {
    check_removal(
        "pdfs lease over 5 mb",
        &[
            ("pdfs", "lease over 5 mb"),
            ("over 5 mb", "pdfs about lease"),
        ],
    );
}

#[test]
fn a_filter_that_needs_the_one_removed_goes_with_it() {
    check_removal(
        "videos about boats over 10 minutes",
        &[
            ("videos", "boats"),
            ("over 10 minutes", "videos about boats"),
        ],
    );
}

#[test]
fn removing_the_last_filter_leaves_the_words_or_nothing() {
    check_removal("pdfs", &[("pdfs", "")]);
    check_removal("code: in python", &[("in python", "")]);
    check_removal("lease", &[]);
}

#[test]
fn code_stays_code_without_its_filters() {
    check_removal(
        "code: python function to retry from last week",
        &[
            ("python", "code: function to retry from last week"),
            ("from last week", "code: python function to retry"),
        ],
    );
}

/// Whatever is removed, the words searched for stay, and no filter is new.
#[test]
fn removing_a_filter_changes_nothing_else() {
    let leads = ["", "pdfs ", "pdf files ", "files ", "videos ", "code: "];
    let texts = ["", "lease ", "about the lease ", "of a boat and a dog "];
    let filters = [
        "over 1 mb",
        "from march 2024",
        "between march and june 2023",
        "in Downloads",
        "over 10 minutes",
        "except invoices and receipts",
        "in python",
    ];
    let mut removed = 0;
    for (lead, text) in leads.iter().flat_map(|l| texts.map(|t| (l, t))) {
        for (a, b) in filters.iter().flat_map(|a| filters.map(|b| (a, b))) {
            for q in [
                format!("{lead}{text}{a} {b}"),
                format!("{lead}{text}{a} and {b}"),
                format!("{lead}{a} {text}{b}"),
            ] {
                let folders = indexed_folders(["/h/Downloads".into()]);
                let before = Query::parse_at(&q, NOW, &folders);
                for (filter, left) in removable(&q) {
                    let after = Query::parse_at(&left, NOW, &folders);
                    assert_eq!(after.text, before.text, "{q:?} less {filter:?}: {left:?}");
                    assert!(after.taken.len() < before.taken.len(), "{q:?}: {left:?}");
                    for kept in &after.taken {
                        assert!(before.taken.contains(kept), "{q:?}: {left:?} has {kept:?}");
                    }
                    removed += 1;
                }
            }
        }
    }
    assert!(removed > 1000, "{removed}");
}

#[test]
fn every_condition_is_decided_once() {
    let all = [
        pdf(),
        Condition::Screenshot,
        named("invoices"),
        OVER_5_MB,
        Condition::Length(Side::Under, 60.0),
        Condition::Since(0),
        Condition::Before(0),
        Condition::Modified(End::Since, 0),
        Condition::Taken(End::Before, 0),
        Condition::Camera("iphone".into()),
        Condition::Pixels(Side::Over, 0),
        PYTHON,
        Condition::In(vec!["/h".into()]),
    ];
    for c in all.into_iter().flat_map(|c| [c.clone(), c.not()]) {
        let by_path = c.on_path(Path::new("/a.pdf"), None).is_some();
        assert_ne!(c.sql().is_some(), by_path, "{c:?}");
    }
}

#[test]
fn the_words_taken_are_kept_in_order() {
    assert_eq!(
        parse("pdfs from last week about tax over 1 mb and under 5 mb").taken,
        ["pdfs", "from last week", "over 1 mb", "under 5 mb"]
    );
}

#[test]
fn a_type_goes_by_the_file_name() {
    for (t, yes, no) in [
        (FileType::Pdf, "/a.PDF", "/a.docx"),
        (FileType::Image, "/a.heic", "/a.pdf"),
        (FileType::Video, "/a.mkv", "/a.mp3"),
        (FileType::Audio, "/a.mp3", "/a.mkv"),
        (FileType::Spreadsheet, "/a.csv", "/a.pdf"),
        (FileType::Presentation, "/a.odp", "/a.odt"),
        (FileType::Document, "/a.md", "/a.jpg"),
    ] {
        assert!(holds(&Condition::Type(t), yes), "{t:?} {yes}");
        assert!(!holds(&Condition::Type(t), no), "{t:?} {no}");
    }
}
