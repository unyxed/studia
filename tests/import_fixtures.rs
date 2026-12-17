//! Honesty checks for the synthetic legacy Study v1 characterization fixtures.
//!
//! This test does not implement or exercise the importer. It only verifies that
//! fixture JSON files parse (or fail to parse) as declared in `EXPECTED.md`,
//! that every JSON fixture file is declared, and that documented top-level
//! array counts match the JSON.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const MANIFEST_START: &str = "```fixture-manifest";

#[derive(Debug)]
enum Expect {
    Object(BTreeMap<String, usize>),
    ParseError,
    NonObject,
    NoJson,
}

#[derive(Debug)]
struct ManifestEntry {
    fixture: String,
    file: Option<String>,
    expect: Expect,
}

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("study-v1")
}

fn parse_manifest(text: &str) -> Vec<ManifestEntry> {
    let mut entries = Vec::new();
    let mut in_block = false;
    for raw in text.lines() {
        let line = raw.trim();
        if !in_block {
            if line == MANIFEST_START {
                in_block = true;
            }
            continue;
        }
        if line == "```" {
            return entries;
        }
        if line.is_empty() {
            continue;
        }
        entries.push(parse_manifest_line(line));
    }
    panic!("EXPECTED.md has no closed fixture-manifest block");
}

fn parse_manifest_line(line: &str) -> ManifestEntry {
    let mut tokens: BTreeMap<&str, &str> = BTreeMap::new();
    for token in line.split_whitespace() {
        let (key, value) = token
            .split_once('=')
            .unwrap_or_else(|| panic!("manifest token lacks '=': {token:?}"));
        assert!(
            tokens.insert(key, value).is_none(),
            "duplicate manifest key {key:?} in line {line:?}"
        );
    }

    let fixture = tokens
        .remove("fixture")
        .unwrap_or_else(|| panic!("manifest line lacks fixture=: {line:?}"))
        .to_owned();
    let expect = tokens
        .remove("expect")
        .unwrap_or_else(|| panic!("manifest line lacks expect=: {line:?}"));
    let file = tokens.remove("file").map(str::to_owned);
    let mut arrays = BTreeMap::new();
    for (key, value) in tokens {
        let name = key
            .strip_prefix("array.")
            .unwrap_or_else(|| panic!("unexpected manifest key {key:?} in line {line:?}"));
        let count = value
            .parse::<usize>()
            .unwrap_or_else(|_| panic!("array count is not a number in line {line:?}"));
        arrays.insert(name.to_owned(), count);
    }

    let expect = match expect {
        "object" => {
            assert!(file.is_some(), "object entry needs file= in line {line:?}");
            Expect::Object(arrays)
        }
        "parse-error" => {
            assert!(
                file.is_some(),
                "parse-error entry needs file= in line {line:?}"
            );
            assert!(
                arrays.is_empty(),
                "array counts are only valid for expect=object: {line:?}"
            );
            Expect::ParseError
        }
        "non-object" => {
            assert!(
                file.is_some(),
                "non-object entry needs file= in line {line:?}"
            );
            assert!(
                arrays.is_empty(),
                "array counts are only valid for expect=object: {line:?}"
            );
            Expect::NonObject
        }
        "no-json" => {
            assert!(file.is_none(), "no-json entry cannot name a file: {line:?}");
            assert!(
                arrays.is_empty(),
                "array counts are only valid for expect=object: {line:?}"
            );
            Expect::NoJson
        }
        other => panic!("unknown expect={other:?} in line {line:?}"),
    };

    ManifestEntry {
        fixture,
        file,
        expect,
    }
}

fn collect_json_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries =
        fs::read_dir(dir).unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()));
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| panic!("cannot read entry: {error}"));
        let path = entry.path();
        let file_type = entry
            .file_type()
            .unwrap_or_else(|error| panic!("cannot stat {}: {error}", path.display()));
        if file_type.is_dir() {
            collect_json_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "json") {
            out.push(path);
        }
    }
}

fn relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or_else(|_| panic!("{} is outside fixture root", path.display()))
        .to_string_lossy()
        .replace('\\', "/")
}

fn check_entry(root: &Path, entry: &ManifestEntry, listed: &mut BTreeSet<String>) {
    let fixture_dir = root.join(&entry.fixture);
    assert!(
        fixture_dir.is_dir(),
        "fixture directory missing: {}",
        entry.fixture
    );

    if matches!(entry.expect, Expect::NoJson) {
        let mut files = Vec::new();
        collect_json_files(&fixture_dir, &mut files);
        assert!(
            files.is_empty(),
            "{} is declared no-json but contains {files:?}",
            entry.fixture
        );
        return;
    }

    let file = entry
        .file
        .as_deref()
        .unwrap_or_else(|| panic!("{} entry has no file", entry.fixture));
    let path = fixture_dir.join(file);
    assert!(
        path.is_file(),
        "declared fixture file missing: {}",
        path.display()
    );
    let relative = relative_path(root, &path);
    assert!(
        listed.insert(relative.clone()),
        "file listed more than once in EXPECTED.md: {relative}"
    );

    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let parsed: Result<Value, _> = serde_json::from_str(&text);

    match &entry.expect {
        Expect::ParseError => {
            assert!(
                parsed.is_err(),
                "{} is declared parse-error but parsed as JSON",
                path.display()
            );
        }
        Expect::NonObject => {
            let value = parsed.unwrap_or_else(|error| {
                panic!(
                    "{} is declared non-object but failed to parse: {error}",
                    path.display()
                )
            });
            assert!(
                !value.is_object(),
                "{} is declared non-object but parsed as an object",
                path.display()
            );
        }
        Expect::Object(expected) => {
            let value = parsed.unwrap_or_else(|error| {
                panic!("{} failed to parse as JSON: {error}", path.display())
            });
            let object = value.as_object().unwrap_or_else(|| {
                panic!(
                    "{} is declared object but parsed as non-object",
                    path.display()
                )
            });
            let actual: BTreeMap<String, usize> = object
                .iter()
                .filter_map(|(key, value)| value.as_array().map(|array| (key.clone(), array.len())))
                .collect();
            assert_eq!(
                &actual,
                expected,
                "top-level array counts differ from EXPECTED.md for {}",
                path.display()
            );
        }
        Expect::NoJson => unreachable!(),
    }
}

fn read_fixture_json(root: &Path, relative: &str) -> Value {
    let path = root.join(relative);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()))
}

fn video_seconds_by_date(data: &Value) -> BTreeMap<String, i64> {
    let mut totals = BTreeMap::new();
    let sessions = data["sessions"].as_array().expect("data sessions array");
    for session in sessions {
        let id = session["id"].as_str().expect("session id");
        if !id.starts_with("mpv:") {
            continue;
        }
        let session_day = session["date"].as_str().expect("session date").to_owned();
        let seconds = session["seconds"].as_i64().expect("session seconds");
        *totals.entry(session_day).or_insert(0) += seconds;
    }
    totals
}

#[test]
fn mpv_fixture_watch_totals_are_consistent() {
    let root = fixture_root();
    let data = read_fixture_json(&root, "mpv-out-of-order/share/omarchy/study/data.json");
    let state = read_fixture_json(&root, "mpv-out-of-order/state/study/state.json");

    let session_video = video_seconds_by_date(&data);
    assert_eq!(session_video.get("2026-06-01"), Some(&300));
    assert_eq!(session_video.get("2026-06-02"), Some(&620));
    assert_eq!(session_video.values().sum::<i64>(), 920);

    let mut day_totals = BTreeMap::new();
    let days = state["days"].as_object().expect("state days object");
    for (date, courses) in days {
        let total: i64 = courses
            .as_object()
            .expect("day courses object")
            .values()
            .map(|value| value.as_i64().expect("day seconds"))
            .sum();
        day_totals.insert(date.clone(), total);
    }
    assert_eq!(day_totals, session_video);

    let sessions = data["sessions"].as_array().expect("data sessions array");
    let summary_2026_06_02: i64 = sessions
        .iter()
        .filter(|session| session["date"].as_str() == Some("2026-06-02"))
        .map(|session| session["seconds"].as_i64().expect("session seconds"))
        .sum();
    assert_eq!(summary_2026_06_02, 1_500 + 620);
    assert_eq!(summary_2026_06_02, 2_120);
}

#[test]
fn fixture_json_matches_expected_manifest() {
    let root = fixture_root();
    let expected_path = root.join("EXPECTED.md");
    let text = fs::read_to_string(&expected_path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", expected_path.display()));
    let entries = parse_manifest(&text);
    assert!(!entries.is_empty(), "fixture manifest is empty");

    let mut listed = BTreeSet::new();
    for entry in &entries {
        check_entry(&root, entry, &mut listed);
    }

    let mut all_json = Vec::new();
    collect_json_files(&root, &mut all_json);
    let actual: BTreeSet<String> = all_json
        .iter()
        .map(|path| relative_path(&root, path))
        .collect();
    assert_eq!(
        actual, listed,
        "every fixture JSON file must be declared exactly once in EXPECTED.md"
    );
}
