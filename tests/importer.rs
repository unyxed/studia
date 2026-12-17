//! Phase 02 slices 5-6: legacy importer + CLI integration tests.
//!
//! Every fixture under `tests/fixtures/study-v1/` is exercised against the
//! expectations in `EXPECTED.md`: dry runs write nothing, real imports
//! publish exactly one complete database, sources stay byte-identical,
//! malformed inputs roll back with no ready database, and non-empty
//! destinations are refused. CLI tests use temp HOME/XDG dirs only.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use rusqlite::Connection;
use studia::ids::RoadmapNodeId;
use studia::importer::{ImportError, ImportOptions, ImportReport, import_legacy};
use studia::storage::Storage;
use studia::storage::repo::{OwnerRef, list_tasks_by_owner};

fn fixtures_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("study-v1")
}

fn fixture(name: &str) -> PathBuf {
    fixtures_root().join(name)
}

/// FNV-1a tree snapshot: relative path -> content hash. Used to prove
/// sources are byte-for-byte unchanged by imports (and never read for
/// writes). Note contents are hashed here only because this is the test
/// harness comparing before/after; the importer itself never opens them.
fn hash_tree(root: &Path) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                let bytes = std::fs::read(&path).unwrap();
                let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
                for byte in &bytes {
                    hash ^= u64::from(*byte);
                    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
                }
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(format!("{relative}#{hash}"), hash ^ (bytes.len() as u64));
            }
        }
    }
    out
}

fn copy_tree(source: &Path, dest: &Path) {
    std::fs::create_dir_all(dest).unwrap();
    for entry in std::fs::read_dir(source).unwrap().flatten() {
        let from = entry.path();
        let to = dest.join(entry.file_name());
        if from.is_dir() {
            copy_tree(&from, &to);
        } else {
            std::fs::copy(&from, &to).unwrap();
        }
    }
}

fn options(source: &Path, dest: &Path, dry_run: bool, report: Option<PathBuf>) -> ImportOptions {
    ImportOptions {
        source_root: source.to_path_buf(),
        dest_db: Some(dest.to_path_buf()),
        dry_run,
        report_path: report,
    }
}

fn assert_counts(report: &ImportReport, expected: &[(&str, u64)]) {
    for (key, value) in expected {
        assert_eq!(
            report.count(key),
            *value,
            "count {key}: {}",
            report.human_summary()
        );
    }
}

fn assert_warning_contains(report: &ImportReport, needle: &str) {
    assert!(
        report
            .warnings
            .iter()
            .any(|warning| warning.contains(needle)),
        "expected warning containing {needle:?}; warnings: {:?}",
        report.warnings
    );
}

fn dry_run(name: &str) -> (ImportReport, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("dest/studia.sqlite3");
    let report_path = dir.path().join("report.json");
    let before = hash_tree(&fixture(name));
    let report = import_legacy(&options(
        &fixture(name),
        &dest,
        true,
        Some(report_path.clone()),
    ))
    .unwrap_or_else(|e: ImportError| {
        panic!("dry-run {name} failed: {} ({:?})", e.message, e.report)
    });
    assert!(!dest.exists(), "dry-run {name} created a destination");
    assert!(
        !dir.path().join("dest").exists(),
        "dry-run {name} created the dest dir"
    );
    assert_eq!(
        hash_tree(&fixture(name)),
        before,
        "dry-run {name} changed sources"
    );
    let text = std::fs::read_to_string(&report_path).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed["dry_run"].as_bool(), Some(true));
    (report, dir)
}

#[test]
// Expected-count tables per fixture are clearer as one long test than
// as many tiny ones sharing the dry-run setup.
#[allow(clippy::too_many_lines)]
fn dry_run_counts_match_expected_for_every_fixture() {
    // empty-install: everything zero (timer_preferences is the seeded
    // would-be row), 5 missing-source warnings, no notes.
    let (report, _dir) = dry_run("empty-install");
    assert_counts(
        &report,
        &[
            ("roots", 0),
            ("courses", 0),
            ("lessons", 0),
            ("habits", 0),
            ("tasks", 0),
            ("sessions", 0),
            ("areas", 0),
            ("notes_skipped", 0),
            ("roadmaps", 0),
            ("cached_file_records", 0),
        ],
    );
    assert_eq!(report.warnings.len(), 5, "{:?}", report.warnings);
    for label in [
        "config.json",
        "library.json",
        "state.json",
        "scan.json",
        "data.json",
    ] {
        assert_warning_contains(&report, label);
        assert_eq!(
            report.sources.get(label).map(String::as_str),
            Some("missing")
        );
    }

    // minimal-install
    let (report, _dir) = dry_run("minimal-install");
    assert_counts(
        &report,
        &[
            ("roots", 1),
            ("folders", 0),
            ("courses", 0),
            ("lessons", 0),
            ("areas", 4),
            ("timer_preferences", 1),
            ("habits", 0),
            ("roadmaps", 0),
            ("notes_skipped", 0),
        ],
    );
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    assert_warning_contains(&report, "scan.json");

    // full-install
    let (report, _dir) = dry_run("full-install");
    assert_counts(
        &report,
        &[
            ("roots", 2),
            ("folders", 1),
            ("courses", 3),
            ("lessons", 8),
            ("lesson_overrides", 3),
            ("bookmarks", 2),
            ("progress_entries", 5),
            ("last_playback", 1),
            ("course_watch_day_dates", 2),
            ("course_watch_days", 2),
            ("downloads_imported", 0),
            ("downloads_detected", 1),
            ("course_tasks", 2),
            ("course_links", 2),
            ("roadmaps", 2),
            ("stages", 2),
            ("stage_course_refs", 3),
            ("stage_tasks", 2),
            ("roadmap_tasks", 2),
            ("roadmap_links", 1),
            ("web_definitions", 2),
            ("web_sources", 2),
            ("scan_roots", 3),
            ("cached_file_records", 5),
            ("scan_docs", 1),
            ("habits", 2),
            ("habit_log_dates", 3),
            ("habit_log_marks", 4),
            ("tasks", 3),
            ("sessions", 4),
            ("areas", 4),
            ("notes_skipped", 1),
            ("passwords_skipped", 0),
        ],
    );
    assert_eq!(report.warnings.len(), 8, "{:?}", report.warnings);
    assert_warning_contains(&report, "notes deliberately skipped");
    for unknown in [
        "futureUnknownSetting",
        "futureUnknownCourseField",
        "futureField",
        "futureStoreField",
    ] {
        assert_warning_contains(&report, unknown);
    }
    assert_warning_contains(&report, "registered file is missing");
    assert_warning_contains(&report, "window state ignored");
    assert_warning_contains(&report, "synthetic probe error");

    // duplicate-ids: exactly the 10 documented duplicate warnings.
    let (report, _dir) = dry_run("duplicate-ids");
    assert_counts(
        &report,
        &[
            ("habits", 2),
            ("habit_log_dates", 2),
            ("habit_log_marks", 3),
            ("tasks", 2),
            ("sessions", 2),
            ("areas", 2),
            ("bookmarks", 1),
            ("roadmaps", 1),
            ("stages", 1),
            ("stage_course_refs", 1),
            ("scan_courses", 1),
            ("scan_lessons", 1),
            ("cached_file_records", 1),
            ("lessons", 1),
        ],
    );
    let duplicates: Vec<&String> = report
        .warnings
        .iter()
        .filter(|warning| warning.contains("duplicate"))
        .collect();
    assert_eq!(duplicates.len(), 10, "{:?}", report.warnings);
    assert_eq!(report.warnings.len(), 10, "{:?}", report.warnings);

    // invalid-timestamps: strict skip-with-warning counts.
    let (report, _dir) = dry_run("invalid-timestamps");
    assert_counts(
        &report,
        &[
            ("habits", 1),
            ("habit_log_dates", 1),
            ("habit_log_marks", 1),
            ("tasks", 1),
            ("sessions", 1),
            ("areas", 1),
            ("bookmarks", 1),
            ("roadmap_tasks", 1),
            ("roadmap_links", 0),
            ("progress_entries", 1),
            ("last_playback", 0),
            ("course_watch_day_dates", 1),
            ("watch_day_entries", 1),
            ("downloads_imported", 0),
            ("downloads_detected", 2),
            ("scan_courses", 1),
            ("scan_lessons", 3),
            ("cached_file_records", 2),
        ],
    );
    for skipped in [
        "h-bad-date",
        "h-bad-both",
        "t-neg-ms",
        "t-str-ms",
        "s-bad-date",
        "s-bad-ended",
        "s-zero",
        "bm-bad-iso",
        "bm-no-at",
        "bm-neg-at",
        "task-bad-doneat",
        "link-bad-created",
    ] {
        assert_warning_contains(&report, skipped);
    }
    assert_warning_contains(&report, "invalid scannedAt");

    // oversized-histories: no caps anywhere, no warnings.
    let (report, _dir) = dry_run("oversized-histories");
    assert_counts(
        &report,
        &[
            ("habits", 35),
            ("habit_log_dates", 420),
            ("habit_log_marks", 420),
            ("tasks", 250),
            ("sessions", 2100),
            ("areas", 28),
            ("roots", 1),
            ("roadmaps", 0),
        ],
    );
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);

    // offline-root
    let (report, _dir) = dry_run("offline-root");
    assert_counts(
        &report,
        &[
            ("roots", 1),
            ("courses", 1),
            ("lessons", 2),
            ("cached_file_records", 2),
            ("progress_entries", 2),
            ("bookmarks", 1),
            ("last_playback", 1),
            ("roadmaps", 1),
            ("stages", 1),
            ("stage_course_refs", 2),
            ("unresolved_course_refs", 1),
            ("areas", 4),
        ],
    );
    assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
    assert_warning_contains(&report, "is unavailable");
    assert_warning_contains(&report, "main:Missing Course");

    // moved-lessons
    let (report, _dir) = dry_run("moved-lessons");
    assert_counts(
        &report,
        &[
            ("courses", 1),
            ("lessons", 3),
            ("unresolved_lessons", 1),
            ("scan_lessons", 2),
            ("progress_entries", 2),
            ("bookmarks", 2),
            ("cached_file_records", 2),
        ],
    );
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    assert_warning_contains(&report, "main:Course/Old/99 - Gone.mp4");

    // web-protected: passwords counted as skipped, never present.
    let (report, dir) = dry_run("web-protected");
    assert_counts(
        &report,
        &[
            ("roots", 1),
            ("courses", 1),
            ("web_definitions", 1),
            ("web_sources", 3),
            ("passwords_skipped", 3),
            ("lessons", 3),
            ("cached_file_records", 2),
            ("progress_entries", 1),
            ("last_playback", 1),
            ("areas", 4),
        ],
    );
    assert_eq!(report.warnings.len(), 5, "{:?}", report.warnings);
    assert_warning_contains(&report, "requires reauthentication");
    assert_warning_contains(&report, "https://***@example.invalid/private-toc/");
    assert_warning_contains(&report, "https://***@example.invalid/private-toc/page");
    let human = report.human_summary();
    for secret in [
        "synthetic-secret-password-123",
        "synthetic-secret-video-456",
        "synthetic-secret-site-789",
        "fixture-pass",
        "fixture-user",
    ] {
        assert!(!human.contains(secret), "report leaked {secret}");
        let report_text = std::fs::read_to_string(dir.path().join("report.json")).unwrap();
        assert!(!report_text.contains(secret), "json report leaked {secret}");
    }

    // mpv-out-of-order: no warnings, watch totals 2 dates / 3 entries.
    let (report, _dir) = dry_run("mpv-out-of-order");
    assert_counts(
        &report,
        &[
            ("roots", 1),
            ("courses", 2),
            ("lessons", 3),
            ("cached_file_records", 3),
            ("progress_entries", 3),
            ("last_playback", 1),
            ("course_watch_day_dates", 2),
            ("watch_day_entries", 3),
            ("sessions", 4),
            ("areas", 4),
        ],
    );
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);

    // roadmap-rich
    let (report, _dir) = dry_run("roadmap-rich");
    assert_counts(
        &report,
        &[
            ("roots", 1),
            ("courses", 3),
            ("roadmaps", 2),
            ("stages", 3),
            ("stage_course_refs", 5),
            ("unresolved_course_refs", 1),
            ("roadmap_tasks", 3),
            ("stage_tasks", 4),
            ("roadmap_links", 2),
            ("web_definitions", 1),
            ("scan_courses", 3),
            ("lessons", 6),
            ("cached_file_records", 4),
            ("scan_docs", 0),
            ("progress_entries", 3),
            ("last_playback", 1),
            ("areas", 4),
        ],
    );
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
    assert_warning_contains(&report, "main:Missing Capstone");
}

fn query_strs(conn: &Connection, sql: &str) -> Vec<Vec<String>> {
    let mut stmt = conn.prepare(sql).unwrap();
    let columns = stmt.column_count();
    let rows = stmt
        .query_map([], |row| {
            let mut values = Vec::new();
            for index in 0..columns {
                let value: Option<String> = row.get(index).unwrap_or(None);
                values.push(value.unwrap_or_else(|| "<null>".to_owned()));
            }
            Ok(values)
        })
        .unwrap();
    rows.flatten().collect()
}

fn query_one(conn: &Connection, sql: &str) -> String {
    conn.query_row(sql, [], |row| row.get::<_, String>(0))
        .unwrap()
}

fn query_i64(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap()
}

fn real_import(name: &str) -> (Connection, ImportReport, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("db/studia.sqlite3");
    let report_path = dir.path().join("report.json");
    let before = hash_tree(&fixture(name));
    let report = import_legacy(&options(&fixture(name), &dest, false, Some(report_path)))
        .unwrap_or_else(|e| panic!("real import {name} failed: {} {:?}", e.message, e.report));
    assert!(dest.is_file(), "real import {name} published no database");
    assert_eq!(
        hash_tree(&fixture(name)),
        before,
        "real import {name} changed sources"
    );
    let conn = Connection::open(&dest).unwrap();
    (conn, report, dir)
}

#[test]
// One grouped query pass over the full-install database: splitting it
// would repeat the import setup per section.
#[allow(clippy::too_many_lines)]
fn full_install_real_import_queries_are_sane() {
    let (conn, report, dir) = real_import("full-install");
    assert_eq!(query_i64(&conn, "PRAGMA user_version"), 2);
    assert_counts(
        &report,
        &[
            ("roots", 2),
            ("courses", 3),
            ("lessons", 8),
            ("sessions", 4),
        ],
    );

    // Lesson order swapped by library order; hidden preserved.
    let lessons = query_strs(
        &conn,
        "SELECT id FROM lessons WHERE course_id = 'main:Algorithms' ORDER BY ordinal",
    );
    assert_eq!(
        lessons
            .iter()
            .map(|row| row[0].as_str())
            .collect::<Vec<_>>(),
        vec![
            "main:Algorithms/2 - Graphs.mp4",
            "main:Algorithms/1 - Arrays.mp4",
            "main:Algorithms/Chapters/3 - Trees.mkv",
        ]
    );
    assert_eq!(
        query_i64(
            &conn,
            "SELECT hidden FROM lessons WHERE id = 'main:Algorithms/2 - Graphs.mp4'"
        ),
        1
    );
    // Bookmarks keep fractional positions.
    let bookmarks = query_strs(
        &conn,
        "SELECT CAST(at_seconds AS TEXT) FROM bookmarks ORDER BY at_seconds",
    );
    assert_eq!(bookmarks[0][0], "12.0");
    assert_eq!(bookmarks[1][0], "90.5");
    // Progress + seen semantics (article page seen with 0 duration).
    assert_eq!(
        query_i64(
            &conn,
            "SELECT sequence FROM lesson_progress WHERE lesson_id = 'main:Algorithms/1 - Arrays.mp4'"
        ),
        7
    );
    assert_eq!(
        query_strs(
            &conn,
            "SELECT CAST(duration_seconds AS TEXT) FROM lesson_progress \
             WHERE lesson_id = 'web:def456/web:intro'"
        )[0][0],
        "0.0"
    );
    assert_eq!(
        query_i64(
            &conn,
            "SELECT seen FROM lesson_progress WHERE lesson_id = 'web:def456/web:intro'"
        ),
        1
    );
    assert_eq!(
        query_one(&conn, "SELECT lesson_id FROM last_playback"),
        "web:abc123/youtube:vid00000002"
    );

    // Typed sessions: video rows keep mpv external keys; manual rows keep
    // their focus area by label. Watch time counted once: video sessions
    // and watch-days each total 1500s and are NOT additive in summaries.
    let video_total: i64 = query_i64(
        &conn,
        "SELECT COALESCE(SUM(seconds), 0) FROM focus_sessions WHERE source = 'video'",
    );
    let watch_total: i64 = query_i64(
        &conn,
        "SELECT COALESCE(SUM(watched_seconds), 0) FROM course_watch_days",
    );
    assert_eq!(video_total, 1500);
    assert_eq!(watch_total, 1500);
    assert_eq!(
        query_one(
            &conn,
            "SELECT external_key FROM focus_sessions WHERE id = 'mpv:2026-03-04:main:Algorithms'"
        ),
        "mpv:2026-03-04:main:Algorithms"
    );
    assert_eq!(
        query_one(
            &conn,
            "SELECT focus_area_id FROM focus_sessions WHERE id = 's_0001'"
        ),
        "Focus"
    );

    // Tasks by owner, timestamps normalized to UTC storage form.
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM tasks WHERE owner_kind = 'global'"
        ),
        3
    );
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM tasks WHERE owner_kind = 'course'"
        ),
        2
    );
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM tasks WHERE owner_kind = 'roadmap'"
        ),
        2
    );
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM tasks WHERE owner_kind = 'stage'"
        ),
        2
    );
    assert_eq!(
        query_one(&conn, "SELECT done_at FROM tasks WHERE id = 'ct_0002'"),
        "2026-03-02T10:15:30.000000000Z"
    );
    assert_eq!(
        query_one(&conn, "SELECT created_at FROM tasks WHERE id = 't_0001'"),
        "2026-01-01T12:00:00.000000000Z"
    );
    // Owned legacy tasks have no createdAt: documented epoch sentinel.
    assert_eq!(
        query_one(&conn, "SELECT created_at FROM tasks WHERE id = 'ct_0001'"),
        "1970-01-01T00:00:00.000000000Z"
    );
    assert_eq!(
        query_one(&conn, "SELECT tag FROM tasks WHERE id = 't_0002'"),
        "health"
    );
    // Snippet link metadata preserves the truncated flag.
    let snippet_meta = query_one(&conn, "SELECT metadata FROM links WHERE id = 'cl_0002'");
    assert!(
        snippet_meta.contains("\"truncated\":true"),
        "{snippet_meta}"
    );
    assert_eq!(
        query_one(&conn, "SELECT url_or_text FROM links WHERE id = 'cl_0002'"),
        "BFS uses a queue."
    );

    // Roadmap graph: stage nodes keep legacy stage IDs, chain + course
    // edges are UUID-keyed, rm_0002 is empty.
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM roadmap_nodes WHERE kind = 'stage' AND id IN ('stg_0001', 'stg_0002')"
        ),
        2
    );
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM roadmap_edges WHERE roadmap_id = 'rm_0001'"
        ),
        4
    );
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM roadmap_edges WHERE roadmap_id = 'rm_0002'"
        ),
        0
    );
    let edge_ids = query_strs(&conn, "SELECT id FROM roadmap_edges");
    for row in &edge_ids {
        assert_eq!(row[0].len(), 36, "edge id must be an opaque UUID: {row:?}");
        assert!(!row[0].contains("->"));
    }

    // Habits/logs/areas/timer via repository + raw queries.
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM habit_logs"), 4);
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM habits"), 2);
    assert_eq!(
        query_strs(
            &conn,
            "SELECT CAST(focus_seconds AS TEXT) || '/' || CAST(break_seconds AS TEXT) FROM timer_preferences"
        )[0][0],
        "1500/300"
    );
    assert_eq!(
        query_one(
            &conn,
            "SELECT value FROM app_preferences WHERE key = 'timer.last_label'"
        ),
        "Coding"
    );
    // Probe cache: error row retained as cache metadata, not a 0s probe.
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM probe_cache"), 5);
    assert_eq!(
        query_one(
            &conn,
            "SELECT error FROM probe_cache WHERE path = 'main:Algorithms/Chapters/3 - Trees.mkv'"
        ),
        "synthetic probe error"
    );
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM scan_docs"), 1);
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM web_sources"), 2);
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM downloads"), 0);

    // Repository-level owner queries work on imported data.
    let storage = Storage::open(dir.path().join("db/studia.sqlite3").as_path()).unwrap();
    let stage_tasks = storage
        .execute(|conn| {
            list_tasks_by_owner(
                conn,
                &OwnerRef::Stage(RoadmapNodeId::parse("stg_0001").unwrap()),
            )
        })
        .unwrap();
    assert_eq!(stage_tasks.len(), 1);
    assert_eq!(stage_tasks[0].id.as_str(), "st_0001");
}

/// DFS cycle check (1 = on stack, 2 = done) for test-side graph sanity.
fn visit_node(
    node: &str,
    adjacency: &BTreeMap<String, Vec<String>>,
    visited: &mut BTreeMap<String, u8>,
) -> bool {
    match visited.get(node) {
        Some(1) => return false, // back edge: cycle
        Some(2) => return true,
        _ => {}
    }
    visited.insert(node.to_owned(), 1);
    if let Some(next) = adjacency.get(node) {
        for target in next {
            if !visit_node(target, adjacency, visited) {
                return false;
            }
        }
    }
    visited.insert(node.to_owned(), 2);
    true
}

#[test]
fn roadmap_rich_graph_and_continue_inputs_are_sane() {
    let (conn, _report, _dir) = real_import("roadmap-rich");
    // 8 nodes for rm_fullstack: 3 stages + 5 course refs.
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM roadmap_nodes WHERE roadmap_id = 'rm_fullstack'"
        ),
        8
    );
    // Stage chain: exactly 2 stage->stage edges.
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM roadmap_edges e \
             JOIN roadmap_nodes a ON a.id = e.from_node_id \
             JOIN roadmap_nodes b ON b.id = e.to_node_id \
             WHERE e.roadmap_id = 'rm_fullstack' AND a.kind = 'stage' AND b.kind = 'stage'"
        ),
        2
    );
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM roadmap_edges WHERE roadmap_id = 'rm_fullstack'"
        ),
        7
    );
    // Web Basics appears as two distinct course nodes referencing one course.
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM roadmap_nodes \
             WHERE roadmap_id = 'rm_fullstack' AND referenced_course_id = 'main:Web Basics'"
        ),
        2
    );
    // Unresolved capstone node: blocked input for Continue (no course).
    let unresolved = query_strs(
        &conn,
        "SELECT title FROM roadmap_nodes \
         WHERE roadmap_id = 'rm_fullstack' AND kind = 'course' AND referenced_course_id IS NULL",
    );
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0][0], "main:Missing Capstone");
    // Every course node has an incoming edge (stage or previous course):
    // a sane Continue/topological input graph, and the graph is acyclic.
    let edges = query_strs(
        &conn,
        "SELECT from_node_id || '|' || to_node_id FROM roadmap_edges WHERE roadmap_id = 'rm_fullstack'",
    );
    assert_eq!(edges.len(), 7);
    let mut adjacency: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for edge in &edges {
        let (from, to) = edge[0].split_once('|').unwrap();
        adjacency
            .entry(from.to_owned())
            .or_default()
            .push(to.to_owned());
    }
    let mut visited: BTreeMap<String, u8> = BTreeMap::new();
    for node in adjacency.keys() {
        assert!(
            visit_node(node, &adjacency, &mut visited),
            "roadmap graph must be acyclic"
        );
    }
    // Multiline snippet text preserved verbatim.
    assert_eq!(
        query_one(&conn, "SELECT url_or_text FROM links WHERE id = 'rml-2'"),
        "git status\ngit log --oneline"
    );
    // Article progress: seen with zero duration.
    assert_eq!(
        query_i64(
            &conn,
            "SELECT seen FROM lesson_progress WHERE lesson_id = 'web:site01/web:basics'"
        ),
        1
    );
}

#[test]
fn mpv_sessions_watch_days_and_progress_sequences_are_preserved() {
    let (conn, _report, _dir) = real_import("mpv-out-of-order");
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM focus_sessions WHERE source = 'video'"
        ),
        3
    );
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM focus_sessions WHERE source != 'video'"
        ),
        1
    );
    // 2026-06-02 summary: manual 1500 + video 620 = 2120 (watch days are
    // the same video time, not additive).
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COALESCE(SUM(seconds), 0) FROM focus_sessions WHERE local_date = '2026-06-02'"
        ),
        2120
    );
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COALESCE(SUM(watched_seconds), 0) FROM course_watch_days WHERE local_date = '2026-06-02'"
        ),
        620
    );
    // Per-lesson sequences preserved exactly, never renumbered.
    for (lesson, seq) in [
        ("main:Video Course/01 - First.mp4", 9),
        ("main:Video Course/02 - Second.mp4", 3),
        ("web:mpv001/vimeo:123456789", 12),
    ] {
        assert_eq!(
            query_i64(
                &conn,
                &format!("SELECT sequence FROM lesson_progress WHERE lesson_id = '{lesson}'")
            ),
            seq
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn moved_offline_invalid_and_web_imports_keep_unresolved_metadata() {
    // Moved lessons: stale lesson retained unavailable with metadata.
    let (conn, _report, _dir) = real_import("moved-lessons");
    assert_eq!(
        query_one(
            &conn,
            "SELECT availability FROM lessons WHERE id = 'main:Course/Old/99 - Gone.mp4'"
        ),
        "unavailable"
    );
    assert_eq!(
        query_one(
            &conn,
            "SELECT title FROM lessons WHERE id = 'main:Course/Old/99 - Gone.mp4'"
        ),
        "Gone (custom)"
    );
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM bookmarks"), 2);
    assert_eq!(
        query_i64(
            &conn,
            "SELECT sequence FROM lesson_progress WHERE lesson_id = 'main:Course/Old/99 - Gone.mp4'"
        ),
        2
    );
    assert_eq!(
        query_i64(
            &conn,
            "SELECT sequence FROM lesson_progress WHERE lesson_id = 'main:Course/Moved/01 - Intro.mp4'"
        ),
        4
    );

    // Offline root: lessons unavailable, but progress/bookmarks remain.
    let (conn, _report, _dir) = real_import("offline-root");
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM lessons WHERE availability = 'available'"
        ),
        0
    );
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM lesson_progress"), 2);
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM bookmarks"), 1);

    // Invalid timestamps: only valid rows land; the watch-day stub course
    // web:x exists so its one valid entry is retained.
    let (conn, _report, _dir) = real_import("invalid-timestamps");
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM habits"), 1);
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM focus_sessions"), 1);
    assert_eq!(
        query_i64(&conn, "SELECT COUNT(*) FROM course_watch_days"),
        1
    );
    assert_eq!(
        query_one(&conn, "SELECT course_id FROM course_watch_days"),
        "web:x"
    );
    assert_eq!(
        query_i64(&conn, "SELECT COUNT(*) FROM courses WHERE id = 'web:x'"),
        1
    );

    // Web protected: no secret bytes anywhere in DB or report file.
    let (_conn, _report, dir) = real_import("web-protected");
    let db_path = dir.path().join("db/studia.sqlite3");
    let db_bytes = std::fs::read(&db_path).unwrap();
    let report_bytes = std::fs::read(dir.path().join("report.json")).unwrap();
    for secret in [
        b"synthetic-secret-password-123".as_slice(),
        b"synthetic-secret-video-456".as_slice(),
        b"synthetic-secret-site-789".as_slice(),
        b"fixture-pass",
        b"fixture-user",
    ] {
        assert!(
            !db_bytes.windows(secret.len()).any(|w| w == secret),
            "database leaked a secret"
        );
        assert!(
            !report_bytes.windows(secret.len()).any(|w| w == secret),
            "report leaked a secret"
        );
    }
    let conn = Connection::open(&db_path).unwrap();
    assert_eq!(
        query_i64(
            &conn,
            "SELECT COUNT(*) FROM web_sources WHERE requires_auth = 1"
        ),
        3
    );
    assert_eq!(
        query_one(
            &conn,
            "SELECT url FROM web_sources WHERE course_id = 'web:prot999' AND kind = 'site'"
        ),
        "https://example.invalid/private-toc/"
    );
}

#[test]
fn minimal_and_oversized_real_imports_publish_complete_databases() {
    let (conn, _report, _dir) = real_import("minimal-install");
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM library_roots"), 1);
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM focus_areas"), 4);
    assert_eq!(
        query_strs(
            &conn,
            "SELECT CAST(focus_seconds AS TEXT) FROM timer_preferences"
        )[0][0],
        "1500"
    );

    let (conn, _report, _dir) = real_import("oversized-histories");
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM habits"), 35);
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM habit_logs"), 420);
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM tasks"), 250);
    assert_eq!(
        query_i64(&conn, "SELECT COUNT(*) FROM focus_sessions"),
        2100
    );
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM focus_areas"), 28);
}

#[test]
fn malformed_fixtures_fail_without_a_ready_database() {
    for (name, needle) in [
        ("truncated-config", "config.json"),
        ("non-object-library", "library.json"),
        ("syntax-state", "state.json"),
        ("non-object-data", "data.json"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("db/studia.sqlite3");
        let report_path = dir.path().join("report.json");
        let source = fixture("malformed-json").join(name);
        let before = hash_tree(&source);
        let error =
            import_legacy(&options(&source, &dest, false, Some(report_path.clone()))).unwrap_err();
        assert!(
            error.message.contains(needle),
            "{name}: error {:?} must name {needle}",
            error.message
        );
        assert!(!dest.exists(), "{name} published a database");
        assert!(
            !dir.path().join("db").exists(),
            "{name} left staging artifacts"
        );
        assert_eq!(hash_tree(&source), before);
        let report = error.report.expect("fatal report");
        assert_eq!(report.count("habits"), 0);
        assert_eq!(report.count("courses"), 0);
        assert_ne!(report.errors.len(), 0);
        let text = std::fs::read_to_string(&report_path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["errors"].as_array().map(Vec::len), Some(1));
    }

    // empty-scan: malformed cache warns loudly, continues as empty cache,
    // and (with no durable sources) refuses to publish an empty database.
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("db/studia.sqlite3");
    let source = fixture("malformed-json/empty-scan");
    let dry = import_legacy(&options(&source, &dest, true, None)).unwrap();
    assert_warning_contains(&dry, "scan.json is malformed");
    assert_eq!(dry.count("cached_file_records"), 0);
    let error = import_legacy(&options(&source, &dest, false, None)).unwrap_err();
    assert!(
        error.message.contains("no legacy sources"),
        "{:?}",
        error.message
    );
    assert!(!dest.exists());
}

#[test]
fn injected_malformed_and_staging_failure_roll_back_cleanly() {
    // Injected syntax corruption in a copied tree.
    let copied = tempfile::tempdir().unwrap();
    let source = copied.path().join("source");
    copy_tree(&fixture("minimal-install"), &source);
    std::fs::write(
        source.join("share/omarchy/study/data.json"),
        "{\"version\": 1, \"habits\": [",
    )
    .unwrap();
    let before = hash_tree(&source);
    let dest = copied.path().join("out/studia.sqlite3");
    let error = import_legacy(&options(&source, &dest, false, None)).unwrap_err();
    assert!(error.message.contains("data.json"), "{:?}", error.message);
    assert!(!dest.exists());
    let leftovers: Vec<_> = std::fs::read_dir(copied.path().join("out")).map_or_else(
        |_| Vec::new(),
        |entries| entries.flatten().map(|e| e.file_name()).collect::<Vec<_>>(),
    );
    assert!(leftovers.is_empty(), "staging leftovers: {leftovers:?}");
    assert_eq!(hash_tree(&source), before);

    // Staging parent is a regular file: write fails, nothing published,
    // blocker untouched.
    let blocker_dir = tempfile::tempdir().unwrap();
    let blocker = blocker_dir.path().join("blocker");
    std::fs::write(&blocker, b"keep me").unwrap();
    let dest = blocker.join("studia.sqlite3");
    let error =
        import_legacy(&options(&fixture("minimal-install"), &dest, false, None)).unwrap_err();
    assert_ne!(error.message, "");
    assert_eq!(std::fs::read(&blocker).unwrap(), b"keep me");
    assert!(!dest.exists());
}

#[test]
fn destination_refusal_protects_nonempty_databases() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("studia.sqlite3");
    std::fs::write(&dest, b"pre-existing").unwrap();
    let error = import_legacy(&options(&fixture("full-install"), &dest, false, None)).unwrap_err();
    assert!(error.message.contains("refusing"), "{:?}", error.message);
    assert_eq!(std::fs::read(&dest).unwrap(), b"pre-existing");

    // A zero-byte placeholder may be replaced by a real import...
    std::fs::write(&dest, b"").unwrap();
    import_legacy(&options(&fixture("full-install"), &dest, false, None)).unwrap();
    let published = std::fs::read(&dest).unwrap();
    assert_ne!(published.len(), 0);
    // ...but a second import into the published database is refused and
    // leaves it byte-identical.
    let error = import_legacy(&options(&fixture("full-install"), &dest, false, None)).unwrap_err();
    assert!(error.message.contains("refusing"), "{:?}", error.message);
    assert_eq!(std::fs::read(&dest).unwrap(), published);
}

#[test]
fn empty_install_real_import_refuses_to_publish() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("studia.sqlite3");
    let error = import_legacy(&options(&fixture("empty-install"), &dest, false, None)).unwrap_err();
    assert!(
        error.message.contains("no legacy sources"),
        "{:?}",
        error.message
    );
    assert!(!dest.exists());
}

#[test]
fn downloads_register_only_existing_regular_files() {
    let copied = tempfile::tempdir().unwrap();
    let source = copied.path().join("source");
    copy_tree(&fixture("full-install"), &source);
    let media = copied.path().join("download.mkv");
    std::fs::write(&media, b"x".repeat(123)).unwrap();
    let state_path = source.join("state/study/state.json");
    let mut state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&state_path).unwrap()).unwrap();
    state["downloads"]["web:abc123/youtube:vid00000001"]["path"] =
        serde_json::Value::String(media.to_string_lossy().into_owned());
    std::fs::write(&state_path, serde_json::to_string_pretty(&state).unwrap()).unwrap();
    let media_before = std::fs::read(&media).unwrap();

    let dest = copied.path().join("out/studia.sqlite3");
    let report = import_legacy(&options(&source, &dest, false, None)).unwrap();
    assert_eq!(report.count("downloads_imported"), 1);
    assert_eq!(report.count("downloads_detected"), 1);
    let conn = Connection::open(&dest).unwrap();
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM downloads"), 1);
    assert_eq!(
        query_i64(&conn, "SELECT size_bytes FROM downloads"),
        12_345_678,
        "legacy registered size is preserved"
    );
    let canonical = query_one(&conn, "SELECT canonical_path FROM downloads");
    assert!(canonical.ends_with("download.mkv"), "{canonical}");
    assert_eq!(
        std::fs::read(&media).unwrap(),
        media_before,
        "media file touched"
    );

    // A directory is not a regular file: not registered.
    let dir_source = copied.path().join("source2");
    copy_tree(&fixture("full-install"), &dir_source);
    let state_path2 = dir_source.join("state/study/state.json");
    let mut state2: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&state_path2).unwrap()).unwrap();
    state2["downloads"]["web:abc123/youtube:vid00000001"]["path"] =
        serde_json::Value::String(copied.path().to_string_lossy().into_owned());
    std::fs::write(&state_path2, serde_json::to_string_pretty(&state2).unwrap()).unwrap();
    let report2 = import_legacy(&options(
        &dir_source,
        &copied.path().join("out2/studia.sqlite3"),
        false,
        None,
    ))
    .unwrap();
    assert_eq!(report2.count("downloads_imported"), 0);
    assert_warning_contains(&report2, "registered file is missing");
}

#[test]
fn covers_directory_is_noted_without_importing_binaries() {
    let copied = tempfile::tempdir().unwrap();
    let source = copied.path().join("source");
    copy_tree(&fixture("minimal-install"), &source);
    let covers = source.join("cache/study/covers");
    std::fs::create_dir_all(&covers).unwrap();
    std::fs::write(covers.join("cover.webp"), b"not a real cover").unwrap();
    let dest = copied.path().join("out.sqlite3");
    let report = import_legacy(&options(&source, &dest, true, None)).unwrap();
    assert_eq!(
        report.sources.get("covers").map(String::as_str),
        Some("present")
    );
    assert_eq!(report.count("courses"), 0);
    assert!(!dest.exists());
}

fn cli_command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_studia"));
    command.env_remove("XDG_CONFIG_HOME");
    command.env_remove("XDG_DATA_HOME");
    command.env_remove("XDG_STATE_HOME");
    command.env_remove("XDG_CACHE_HOME");
    command.env_remove("XDG_RUNTIME_DIR");
    command
}

#[test]
fn cli_dry_run_and_real_import_use_temp_paths_only() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let dest = dir.path().join("data/studia.sqlite3");
    let report_path = dir.path().join("report.json");

    let output = cli_command()
        .env("HOME", &home)
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .env("XDG_CACHE_HOME", dir.path().join("cache"))
        .args([
            "import",
            "--from",
            fixture("full-install").to_string_lossy().as_ref(),
            "--dry-run",
            "--dest",
            dest.to_string_lossy().as_ref(),
            "--report",
            report_path.to_string_lossy().as_ref(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("dry-run"), "{stdout}");
    assert!(stdout.contains("habits: 2"), "{stdout}");
    assert!(!dest.exists(), "CLI dry-run wrote a database");
    let parsed: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&report_path).unwrap()).unwrap();
    assert_eq!(parsed["counts"]["habits"], 2);

    let output = cli_command()
        .env("HOME", &home)
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .args([
            "import",
            "--from",
            fixture("full-install").to_string_lossy().as_ref(),
            "--dest",
            dest.to_string_lossy().as_ref(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(dest.is_file());

    // Second real import into the same destination: nonzero + refusal.
    let output = cli_command()
        .env("HOME", &home)
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .args([
            "import",
            "--from",
            fixture("full-install").to_string_lossy().as_ref(),
            "--dest",
            dest.to_string_lossy().as_ref(),
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("refusing"), "{stderr}");
}

#[test]
fn cli_failure_exits_nonzero_and_writes_no_database() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let dest = dir.path().join("studia.sqlite3");
    let output = cli_command()
        .env("HOME", &home)
        .env("XDG_DATA_HOME", dir.path())
        .args([
            "import",
            "--from",
            fixture("malformed-json/truncated-config")
                .to_string_lossy()
                .as_ref(),
            "--dest",
            dest.to_string_lossy().as_ref(),
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("config.json"), "{stderr}");
    assert!(!dest.exists());

    // Missing required --from is a clap usage error (nonzero).
    let output = cli_command()
        .env("HOME", &home)
        .args(["import"])
        .output()
        .unwrap();
    assert!(!output.status.success());
}

#[test]
fn cli_default_destination_uses_temp_xdg_and_help_needs_no_display() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();

    // --help is handled by clap before any GPUI/window initialization.
    let output = cli_command()
        .env("HOME", &home)
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("import"));
    assert!(!dir.path().join("data/studia/studia.sqlite3").exists());

    // Without --dest the importer resolves the XDG database path under
    // the temp HOME/XDG dirs only.
    let output = cli_command()
        .env("HOME", &home)
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .env("XDG_CACHE_HOME", dir.path().join("cache"))
        .args([
            "import",
            "--from",
            fixture("minimal-install").to_string_lossy().as_ref(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(dir.path().join("data/studia/studia.sqlite3").is_file());
}

#[test]
fn path_overlap_guards_protect_copied_fixtures() {
    let copied = tempfile::tempdir().unwrap();
    let source = copied.path().join("source");
    copy_tree(&fixture("minimal-install"), &source);
    let before = hash_tree(&source);
    let dest_outside = copied.path().join("outside/studia.sqlite3");
    let data_file = source.join("share/omarchy/study/data.json");
    let state_file = source.join("state/study/state.json");

    // Destination exactly on a legacy source file.
    let error = import_legacy(&options(&source, &data_file, false, None)).unwrap_err();
    assert!(
        error.message.contains("matches a legacy source file"),
        "{}",
        error.message
    );
    assert_eq!(hash_tree(&source), before);

    // Destination inside the source root (incl. a not-yet-created subdir).
    let inside = source.join("out.sqlite3");
    let error = import_legacy(&options(&source, &inside, false, None)).unwrap_err();
    assert!(
        error.message.contains("inside the legacy source root"),
        "{}",
        error.message
    );
    assert!(!inside.exists());
    let nested = source.join("nested/db.sqlite3");
    let error = import_legacy(&options(&source, &nested, false, None)).unwrap_err();
    assert!(
        error.message.contains("inside the legacy source root"),
        "{}",
        error.message
    );
    assert!(!source.join("nested").exists());
    assert_eq!(hash_tree(&source), before);

    // Report exactly on a legacy source file (destination is outside).
    let error = import_legacy(&options(
        &source,
        &dest_outside,
        false,
        Some(state_file.clone()),
    ))
    .unwrap_err();
    assert!(
        error.message.contains("matches a legacy source file"),
        "{}",
        error.message
    );
    assert!(!dest_outside.exists());
    assert_eq!(hash_tree(&source), before);

    // Report inside the source root, real and dry runs alike.
    let report_inside = source.join("report.json");
    let error = import_legacy(&options(
        &source,
        &dest_outside,
        false,
        Some(report_inside.clone()),
    ))
    .unwrap_err();
    assert!(
        error.message.contains("inside the legacy source root"),
        "{}",
        error.message
    );
    let error = import_legacy(&options(
        &source,
        &dest_outside,
        true,
        Some(report_inside.clone()),
    ))
    .unwrap_err();
    assert!(
        error.message.contains("inside the legacy source root"),
        "{}",
        error.message
    );
    assert!(!report_inside.exists());
    assert_eq!(hash_tree(&source), before);

    // Report and destination naming the same (outside) file.
    let same = copied.path().join("same.sqlite3");
    std::fs::write(&same, b"keep me").unwrap();
    let error = import_legacy(&options(&source, &same, false, Some(same.clone()))).unwrap_err();
    assert!(error.message.contains("same file"), "{}", error.message);
    assert_eq!(std::fs::read(&same).unwrap(), b"keep me");
    assert_eq!(hash_tree(&source), before);

    // Spelling the destination through a symlinked parent into the
    // source root is caught on canonicalized paths.
    let link = copied.path().join("source-link");
    std::os::unix::fs::symlink(&source, &link).unwrap();
    let via_link = link.join("share/omarchy/study/data.json");
    let error = import_legacy(&options(&source, &via_link, false, None)).unwrap_err();
    assert!(
        error.message.contains("matches a legacy source file"),
        "{}",
        error.message
    );
    assert_eq!(hash_tree(&source), before);
}

#[test]
fn lesson_source_identity_collision_skips_without_rollback() {
    let copied = tempfile::tempdir().unwrap();
    let source = copied.path().join("source");
    copy_tree(&fixture("moved-lessons"), &source);
    let scan_path = source.join("cache/study/scan.json");
    let mut scan: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&scan_path).unwrap()).unwrap();
    // A second lesson ID carrying the first lesson's relpath: distinct
    // ID, same (course_id, source_identity) UNIQUE key in the schema.
    scan["roots"]["main"]["courses"][0]["lessons"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "main:Course/Other/01 - Intro.mp4",
            "relpath": "Course/Moved/01 - Intro.mp4",
            "name": "01 - Intro.mp4",
            "group": "",
            "size": 999,
            "mtimeNs": 1,
            "title": "Duplicate identity",
            "number": 99
        }));
    std::fs::write(&scan_path, serde_json::to_string_pretty(&scan).unwrap()).unwrap();

    let dest = copied.path().join("out/studia.sqlite3");
    // Real import succeeds: the collision is a planned skip, not a
    // whole-transaction rollback.
    let report = import_legacy(&options(&source, &dest, false, None)).unwrap();
    assert_eq!(report.count("lessons"), 3, "{}", report.human_summary());
    assert_eq!(report.count("scan_lessons"), 2);
    assert_warning_contains(&report, "source identity collides");
    let conn = Connection::open(&dest).unwrap();
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM lessons"), 3);
    assert_eq!(
        query_one(
            &conn,
            "SELECT title FROM lessons WHERE id = 'main:Course/Moved/01 - Intro.mp4'"
        ),
        "Intro (custom)"
    );
}

#[test]
fn downloads_symlink_escape_is_skipped_and_target_untouched() {
    let copied = tempfile::tempdir().unwrap();
    let outside_dir = tempfile::tempdir().unwrap();
    let outside_file = outside_dir.path().join("secret.mkv");
    std::fs::write(&outside_file, b"outside-data").unwrap();
    let source = copied.path().join("source");
    copy_tree(&fixture("full-install"), &source);
    let link_path = copied.path().join("linked.mkv");
    std::os::unix::fs::symlink(&outside_file, &link_path).unwrap();
    let state_path = source.join("state/study/state.json");
    let mut state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&state_path).unwrap()).unwrap();
    state["downloads"]["web:abc123/youtube:vid00000001"]["path"] =
        serde_json::Value::String(link_path.to_string_lossy().into_owned());
    std::fs::write(&state_path, serde_json::to_string_pretty(&state).unwrap()).unwrap();

    let dest = copied.path().join("out/studia.sqlite3");
    let report = import_legacy(&options(&source, &dest, false, None)).unwrap();
    assert_eq!(report.count("downloads_imported"), 0);
    assert_warning_contains(&report, "symbolic link escapes");
    assert_eq!(std::fs::read(&outside_file).unwrap(), b"outside-data");
}

#[test]
fn publish_race_file_created_during_staging_survives() {
    // Deterministic-ish race: enlarge the import so the staging window
    // is wide, spawn the import in a thread, watch the destination
    // directory for the staging file, then create the destination.
    let copied = tempfile::tempdir().unwrap();
    let source = copied.path().join("source");
    copy_tree(&fixture("oversized-histories"), &source);
    let data_path = source.join("share/omarchy/study/data.json");
    let mut data: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&data_path).unwrap()).unwrap();
    let sessions = data["sessions"].as_array_mut().unwrap();
    for index in 2100_u64..32_100 {
        sessions.push(serde_json::json!({
            "id": format!("s{index:05}"),
            "label": "Focus",
            "seconds": 60,
            "endedAt": 1_735_689_600_000_u64 + index * 60_000,
            "date": "2025-01-01"
        }));
    }
    std::fs::write(&data_path, serde_json::to_string_pretty(&data).unwrap()).unwrap();
    let before = hash_tree(&source);

    let out_dir = copied.path().join("out");
    std::fs::create_dir_all(&out_dir).unwrap();
    let dest = out_dir.join("studia.sqlite3");
    let thread_dest = dest.clone();
    let thread_source = source.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = import_legacy(&options(&thread_source, &thread_dest, false, None));
        let _ = tx.send(result.map(|_| ()).map_err(|e| e.message));
    });

    let mut racer_created = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while std::time::Instant::now() < deadline {
        let staging_seen = std::fs::read_dir(&out_dir).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|entry| entry.file_name().to_string_lossy().contains(".staging-"))
        });
        if staging_seen
            && std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&dest)
                .is_ok_and(|mut file| {
                    use std::io::Write as _;
                    file.write_all(b"racer").is_ok()
                })
        {
            racer_created = true;
            break;
        }
        if rx.try_recv().is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(racer_created, "test never observed the staging window");
    let result = rx.recv().unwrap();
    let message = result.unwrap_err();
    assert!(message.contains("appeared during import"), "{message}");
    assert_eq!(
        std::fs::read(&dest).unwrap(),
        b"racer",
        "racer file must stay intact"
    );
    let leftovers: Vec<String> = std::fs::read_dir(&out_dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".staging-") || name.contains(".replaced-"))
        .collect();
    assert!(leftovers.is_empty(), "staging leftovers: {leftovers:?}");
    assert_eq!(hash_tree(&source), before);
}

#[test]
fn overlap_guard_link_dotdot_uses_kernel_semantics() {
    // Layout: <tmp>/elsewhere/sub (symlink target), <tmp>/elsewhere/source
    // (fixture copy = source root), <tmp>/link -> elsewhere/sub.
    // Kernel-wise link/.. == elsewhere, so link/../source/... is INSIDE
    // the source root and must be refused, while link/../outside/... is
    // a legitimately outside destination and must pass.
    let copied = tempfile::tempdir().unwrap();
    let elsewhere = copied.path().join("elsewhere");
    let sub = elsewhere.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let source = elsewhere.join("source");
    copy_tree(&fixture("minimal-install"), &source);
    let before = hash_tree(&source);
    let link = copied.path().join("link");
    std::os::unix::fs::symlink(&sub, &link).unwrap();

    // Refused: spelled through the symlink, lands inside the source root.
    let dest_inside = link.join("../source/out.sqlite3");
    let error = import_legacy(&options(&source, &dest_inside, false, None)).unwrap_err();
    assert!(
        error.message.contains("inside the legacy source root"),
        "{}",
        error.message
    );
    assert!(!elsewhere.join("source/out.sqlite3").exists());
    assert_eq!(hash_tree(&source), before);

    // Also refused as a report path on the same spelling.
    let report_inside = link.join("../source/report.json");
    let error = import_legacy(&options(
        &source,
        &copied.path().join("outside.sqlite3"),
        true,
        Some(report_inside),
    ))
    .unwrap_err();
    assert!(
        error.message.contains("inside the legacy source root"),
        "{}",
        error.message
    );
    assert!(!elsewhere.join("source/report.json").exists());
    assert_eq!(hash_tree(&source), before);

    // Legit: same spelling lands OUTSIDE the source root
    // (elsewhere/outside/...) and a real import publishes there.
    let dest_outside = link.join("../outside/studia.sqlite3");
    let report = import_legacy(&options(&source, &dest_outside, false, None)).unwrap();
    assert_eq!(report.count("roots"), 1);
    let published = elsewhere.join("outside/studia.sqlite3");
    assert!(
        published.is_file(),
        "legit link/../outside dest must publish"
    );
    let conn = Connection::open(&published).unwrap();
    assert_eq!(query_i64(&conn, "SELECT COUNT(*) FROM library_roots"), 1);
    assert_eq!(hash_tree(&source), before);
}
