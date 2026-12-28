//! The wording understood, and what it filters.

use super::*;

/// 2026-12-27 12:00 UTC.
const NOW: i64 = 1_798_372_800;
const DAY_SECONDS: i64 = 24 * 3600;
const OVER_5_MB: Condition = Condition::Size(Side::Over, 5_000_000);

fn parse(q: &str) -> Query {
    Query::parse_at(q, NOW)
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
        "photos from 2019",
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
    condition.on_path(Path::new(path)).unwrap()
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

#[test]
fn code_queries_are_not_parsed() {
    let got = parse("code: files over 5 mb");
    assert_eq!(got.text, "files over 5 mb");
    assert_eq!(got.kinds, [Kind::Code]);
    assert!(got.filter.is_empty());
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
    ];
    for c in all.into_iter().flat_map(|c| [c.clone(), c.not()]) {
        let by_path = c.on_path(Path::new("/a.pdf")).is_some();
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
