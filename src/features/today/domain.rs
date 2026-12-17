//! Pure Today domain rules: text/tag normalization, task input parsing,
//! validation, and habit streaks.
//!
//! The legacy QML model (`model/StudyModel.js`) normalized store values
//! by silently truncating to fixed widths. For newly entered values this
//! module keeps the same whitespace/tag normalization but reports length
//! and charset violations as typed [`StudyError::InvalidInput`] errors
//! instead of truncating. Imported values are never passed through these
//! validators by the Today service except when the user actually changes
//! them; the legacy-shaped helpers remain available for parity tests and
//! display normalization.

use std::collections::BTreeSet;

use crate::error::StudyError;
use crate::time::LocalDate;

/// Maximum number of habits allowed for new creations. Imported data is
/// never capped or truncated.
pub const MAX_HABITS: usize = 30;

/// Maximum number of global tasks allowed for new creations. Imported
/// data is never capped or truncated.
pub const MAX_TASKS: usize = 200;

/// Maximum length of a newly entered or renamed habit name, in Unicode
/// scalar values (`chars().count()`). Matches the legacy UI cap of 60.
pub const MAX_HABIT_NAME_CHARS: usize = 60;

/// Maximum length of a newly parsed task text (after an inline tag has
/// been removed), in Unicode scalar values. Matches the legacy cap of 140.
pub const MAX_TASK_TEXT_CHARS: usize = 140;

/// Legacy pre-parse cap applied to the raw task input before inline-tag
/// extraction. Only used by the legacy-normalizing parser; new input is
/// rejected rather than truncated.
pub const MAX_TASK_RAW_CHARS: usize = 160;

/// Maximum length of a normalized tag, in Unicode scalar values.
pub const MAX_TAG_CHARS: usize = 20;

/// Legacy cap applied to tag input before stripping invalid characters.
pub const MAX_TAG_INPUT_CHARS: usize = 24;

/// Maximum number of habit completions counted in a streak (legacy loop
/// bound of 400 iterations).
pub const MAX_HABIT_STREAK_DAYS: u32 = 400;

/// Legacy-shaped result of [`parse_task_input`]: the tag is an empty
/// string when absent, matching `StudyModel.parseTaskInput`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedTask {
    /// Cleaned task text with the first inline tag token removed.
    pub text: String,
    /// Cleaned tag without `#`; empty when no tag applies.
    pub tag: String,
}

/// Validated input for creating or editing a task. `tag` is `None` when
/// the task has no tag.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskInput {
    /// Cleaned task text.
    pub text: String,
    /// Strictly validated, normalized tag.
    pub tag: Option<String>,
}

/// Collapse runs of whitespace to single spaces and trim, optionally
/// truncating to `max_len` characters and trimming again (exact port of
/// `StudyModel.cleanText`).
#[must_use]
pub fn clean_text(value: &str, max_len: Option<usize>) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for ch in value.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
    if let Some(max_len) = max_len.filter(|max| *max > 0)
        && out.chars().count() > max_len
    {
        out = out.chars().take(max_len).collect();
        out = out.trim().to_owned();
    }
    out
}

/// Port of `StudyModel.cleanTag`: clean text (capped at 24), strip
/// leading `#`, turn spaces into `-`, lowercase, keep only `[a-z0-9_-]`,
/// and truncate to 20 characters.
#[must_use]
pub fn clean_tag(value: &str) -> String {
    let cleaned = clean_text(value, Some(MAX_TAG_INPUT_CHARS));
    let stripped = cleaned.trim_start_matches('#');
    let mut mapped = String::new();
    for ch in stripped.chars() {
        if ch == ' ' {
            mapped.push('-');
        } else {
            mapped.extend(ch.to_lowercase());
        }
    }
    mapped
        .chars()
        .filter(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || *ch == '_' || *ch == '-')
        .take(MAX_TAG_CHARS)
        .collect()
}

/// Strictly normalize a newly entered tag, returning `Ok(None)` for an
/// empty tag (`""`, whitespace, or only leading `#`s).
///
/// Normalization matches the legacy rules (strip leading `#`, spaces to
/// `-`, lowercase) but invalid characters and lengths over 20 are typed
/// validation errors instead of being silently removed or truncated.
///
/// # Errors
///
/// Returns [`StudyError::InvalidInput`] with field `"tag"` when the
/// normalized tag contains a character outside `[a-z0-9_-]` or exceeds
/// 20 characters.
pub fn normalize_new_tag(raw: &str) -> Result<Option<String>, StudyError> {
    let cleaned = clean_text(raw, None);
    if cleaned.is_empty() {
        return Ok(None);
    }
    let stripped = cleaned.trim_start_matches('#');
    if stripped.is_empty() {
        return Ok(None);
    }
    let mut normalized = String::new();
    for ch in stripped.chars() {
        if ch == ' ' {
            normalized.push('-');
        } else {
            normalized.extend(ch.to_lowercase());
        }
    }
    for ch in normalized.chars() {
        if !(ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-') {
            return Err(StudyError::invalid(
                "tag",
                "tag may contain only letters, digits, '_' and '-'",
            ));
        }
    }
    if normalized.chars().count() > MAX_TAG_CHARS {
        return Err(StudyError::invalid(
            "tag",
            format!("tag must be at most {MAX_TAG_CHARS} characters"),
        ));
    }
    Ok(Some(normalized))
}

/// Validate and normalize a new habit name. Whitespace is collapsed and
/// trimmed; blank or over-60-character names are errors (never truncated).
///
/// # Errors
///
/// Returns [`StudyError::InvalidInput`] with field `"name"` when blank or
/// longer than [`MAX_HABIT_NAME_CHARS`].
pub fn validate_new_habit_name(raw: &str) -> Result<String, StudyError> {
    let name = clean_text(raw, None);
    if name.is_empty() {
        return Err(StudyError::invalid("name", "must not be blank"));
    }
    if name.chars().count() > MAX_HABIT_NAME_CHARS {
        return Err(StudyError::invalid(
            "name",
            format!("name must be at most {MAX_HABIT_NAME_CHARS} characters"),
        ));
    }
    Ok(name)
}

/// Validate a habit rename, allowing an imported name that is already
/// longer than the new-input cap to be submitted unchanged.
///
/// # Errors
///
/// Returns [`StudyError::InvalidInput`] with field `"name"` when blank or
/// when a changed name exceeds [`MAX_HABIT_NAME_CHARS`].
pub fn validate_habit_rename(raw: &str, existing: &str) -> Result<String, StudyError> {
    let name = clean_text(raw, None);
    if name.is_empty() {
        return Err(StudyError::invalid("name", "must not be blank"));
    }
    let existing_normalized = clean_text(existing, None);
    if name.chars().count() > MAX_HABIT_NAME_CHARS && name != existing_normalized {
        return Err(StudyError::invalid(
            "name",
            format!("name must be at most {MAX_HABIT_NAME_CHARS} characters"),
        ));
    }
    Ok(name)
}

fn is_inline_tag_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Find the first inline `#tag` match with the legacy regex semantics:
/// `(?:^|\s)#([A-Za-z0-9_-]{1,20})\b`. Returns `(start, end, capture)`
/// character indices where `start` includes the preceding whitespace
/// character, if any.
fn find_inline_tag(chars: &[char]) -> Option<(usize, usize, String)> {
    for (index, ch) in chars.iter().enumerate() {
        if *ch != '#' {
            continue;
        }
        if index > 0 && chars[index - 1] != ' ' {
            continue;
        }
        let mut run_end = index + 1;
        while run_end < chars.len() && is_inline_tag_char(chars[run_end]) {
            run_end += 1;
        }
        let run_len = run_end - (index + 1);
        if run_len == 0 {
            continue;
        }
        let max_len = run_len.min(MAX_TAG_CHARS);
        for len in (1..=max_len).rev() {
            let last = chars[index + len];
            let after = chars.get(index + 1 + len).copied();
            let boundary = is_word_char(last) != after.is_some_and(is_word_char);
            if boundary {
                let capture: String = chars[index + 1..index + 1 + len].iter().collect();
                let start = if index > 0 { index - 1 } else { 0 };
                let end = index + 1 + len;
                return Some((start, end, capture));
            }
        }
    }
    None
}

fn remove_inline_tag(chars: &[char], start: usize, end: usize) -> String {
    let mut replaced = String::new();
    replaced.extend(chars[..start].iter());
    replaced.push(' ');
    replaced.extend(chars[end..].iter());
    replaced
}

/// Clean a raw task input into text and an optional inline tag without
/// applying any length caps.
fn split_inline_tag(raw_text: &str) -> (String, Option<String>) {
    let raw = clean_text(raw_text, None);
    let chars: Vec<char> = raw.chars().collect();
    if let Some((start, end, capture)) = find_inline_tag(&chars) {
        let replaced = remove_inline_tag(&chars, start, end);
        let text = clean_text(&replaced, None);
        let tag = clean_tag(&capture);
        (text, (!tag.is_empty()).then_some(tag))
    } else {
        (raw, None)
    }
}

/// Exact port of `StudyModel.parseTaskInput`: applies the legacy 160/140
/// character caps and returns an empty tag string when no tag applies.
/// Explicit `explicit_tag` wins over an inline tag, while the inline tag
/// token is still removed from the text.
#[must_use]
pub fn parse_task_input(raw_text: &str, explicit_tag: &str) -> ParsedTask {
    let raw = clean_text(raw_text, Some(MAX_TASK_RAW_CHARS));
    let chars: Vec<char> = raw.chars().collect();
    let mut tag = clean_tag(explicit_tag);
    let text = if let Some((start, end, capture)) = find_inline_tag(&chars) {
        if tag.is_empty() {
            tag = clean_tag(&capture);
        }
        let replaced = remove_inline_tag(&chars, start, end);
        let capped = clean_text(&replaced, Some(MAX_TASK_TEXT_CHARS));
        clean_text(&capped, Some(MAX_TASK_TEXT_CHARS))
    } else {
        clean_text(&raw, Some(MAX_TASK_TEXT_CHARS))
    };
    ParsedTask { text, tag }
}

fn validate_task_text(text: &str) -> Result<(), StudyError> {
    if text.is_empty() {
        return Err(StudyError::invalid("text", "must not be blank"));
    }
    if text.chars().count() > MAX_TASK_TEXT_CHARS {
        return Err(StudyError::invalid(
            "text",
            format!("text must be at most {MAX_TASK_TEXT_CHARS} characters"),
        ));
    }
    Ok(())
}

fn normalize_explicit_tag(explicit_tag: Option<&str>) -> Result<Option<String>, StudyError> {
    match explicit_tag {
        Some(raw) => normalize_new_tag(raw),
        None => Ok(None),
    }
}

/// Validate and normalize new task input.
///
/// Inline `#tag` parsing follows [`parse_task_input`] semantics (first
/// token only, explicit tag takes precedence while the inline token is
/// still stripped), but an explicit tag outside `[a-z0-9_-]` or longer
/// than 20 characters, an empty text, or text longer than 140 characters
/// after tag removal is a typed error instead of silent truncation.
///
/// # Errors
///
/// Returns [`StudyError::InvalidInput`] with field `"text"` or `"tag"`
/// when validation fails.
pub fn parse_new_task_input(
    raw_text: &str,
    explicit_tag: Option<&str>,
) -> Result<TaskInput, StudyError> {
    let (text, inline_tag) = split_inline_tag(raw_text);
    validate_task_text(&text)?;
    let explicit = normalize_explicit_tag(explicit_tag)?;
    let tag = if explicit.is_some() {
        explicit
    } else {
        inline_tag
    };
    Ok(TaskInput { text, tag })
}

/// Validate task input for an edit, preserving imported values that are
/// already longer than the new-input caps when they are unchanged.
///
/// An explicit tag identical to the stored tag is kept verbatim (so an
/// imported tag outside the new-input rules is not rewritten merely by
/// saving an edit); changed tags are strictly validated.
///
/// # Errors
///
/// Returns [`StudyError::InvalidInput`] with field `"text"` or `"tag"`
/// when validation fails for a changed value.
pub fn parse_task_edit_input(
    raw_text: &str,
    explicit_tag: Option<&str>,
    existing_text: &str,
    existing_tag: Option<&str>,
) -> Result<TaskInput, StudyError> {
    let (text, inline_tag) = split_inline_tag(raw_text);
    if text.is_empty() {
        return Err(StudyError::invalid("text", "must not be blank"));
    }
    let existing_normalized = clean_text(existing_text, None);
    if text.chars().count() > MAX_TASK_TEXT_CHARS && text != existing_normalized {
        return Err(StudyError::invalid(
            "text",
            format!("text must be at most {MAX_TASK_TEXT_CHARS} characters"),
        ));
    }
    let keep_existing = matches!(
        (explicit_tag, existing_tag),
        (Some(raw), Some(existing)) if raw == existing
    );
    let tag = if keep_existing {
        existing_tag.map(ToOwned::to_owned)
    } else {
        let explicit = normalize_explicit_tag(explicit_tag)?;
        if explicit.is_some() {
            explicit
        } else {
            inline_tag
        }
    };
    Ok(TaskInput { text, tag })
}

/// Legacy habit streak rule: count consecutive completed local dates
/// ending at `today` when today is complete, otherwise ending at
/// yesterday (so a streak stays alive until the end of today). Capped at
/// 400 iterations like the source model.
///
/// # Errors
///
/// Returns [`StudyError::InvalidDate`] if calendar arithmetic overflows.
pub fn habit_streak(
    completed_dates: &BTreeSet<LocalDate>,
    today: LocalDate,
) -> Result<u32, StudyError> {
    let mut cursor = if completed_dates.contains(&today) {
        today
    } else {
        today.add_days(-1)?
    };
    let mut streak = 0_u32;
    for _ in 0..MAX_HABIT_STREAK_DAYS {
        if !completed_dates.contains(&cursor) {
            break;
        }
        streak = streak.saturating_add(1);
        cursor = cursor.add_days(-1)?;
    }
    Ok(streak)
}

/// Created-date gating rule from `StudyModel.dayStats`: a habit counts
/// toward a day's denominator once its creation date is on or before that
/// day. Completions before creation (the UI permits backfilling) still
/// count as done, matching the source's `max(totalOnDay, doneCount)` rule.
#[must_use]
pub fn habit_expected_on(created_date: LocalDate, date: LocalDate) -> bool {
    created_date <= date
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> LocalDate {
        LocalDate::parse(text).unwrap()
    }

    fn dates(items: &[&str]) -> BTreeSet<LocalDate> {
        items.iter().map(|text| day(text)).collect()
    }

    #[test]
    fn text_cleaning_and_tags_match_legacy_model() {
        assert_eq!(clean_text("  a\r\n\tb  ", Some(60)), "a b");
        assert_eq!(clean_text("abcdef", Some(3)), "abc");
        assert_eq!(clean_text("abc   def", Some(0)), "abc def");
        assert_eq!(clean_tag("#Work Stuff!"), "work-stuff");
        assert_eq!(clean_tag("##"), "");
        assert_eq!(clean_tag("# Work"), "-work");
        assert_eq!(clean_tag("#Home"), "home");
        assert_eq!(
            parse_task_input("Review PR #work", ""),
            ParsedTask {
                text: "Review PR".to_owned(),
                tag: "work".to_owned(),
            }
        );
        assert_eq!(
            parse_task_input("Plain task", "Home"),
            ParsedTask {
                text: "Plain task".to_owned(),
                tag: "home".to_owned(),
            }
        );
    }

    #[test]
    fn inline_tag_parsing_ports_boundary_and_precedence_rules() {
        let parsed = parse_task_input("#work Review PR", "");
        assert_eq!(parsed.text, "Review PR");
        assert_eq!(parsed.tag, "work");

        // Explicit tag wins, but the inline token is still stripped.
        let parsed = parse_task_input("Review #work now", "Home");
        assert_eq!(parsed.text, "Review now");
        assert_eq!(parsed.tag, "home");

        // Only the first inline tag is removed.
        let parsed = parse_task_input("Review #one #two", "");
        assert_eq!(parsed.text, "Review #two");
        assert_eq!(parsed.tag, "one");

        // `#` must start a token (after start/whitespace).
        let parsed = parse_task_input("foo#bar", "");
        assert_eq!(parsed.text, "foo#bar");
        assert_eq!(parsed.tag, "");

        // Word-boundary and greedy/backtracking behavior.
        let parsed = parse_task_input("Review #work!", "");
        assert_eq!(parsed.text, "Review !");
        assert_eq!(parsed.tag, "work");
        let parsed = parse_task_input("Review #a-", "");
        assert_eq!(parsed.text, "Review -");
        assert_eq!(parsed.tag, "a");
        let parsed = parse_task_input("Review #---", "");
        assert_eq!(parsed.text, "Review #---");
        assert_eq!(parsed.tag, "");
        let parsed = parse_task_input("Review #abcdefghijklmnopqrst-", "");
        assert_eq!(parsed.text, "Review -");
        assert_eq!(parsed.tag, "abcdefghijklmnopqrst");
        let parsed = parse_task_input("Review #A_b-9", "");
        assert_eq!(parsed.text, "Review");
        assert_eq!(parsed.tag, "a_b-9");

        // A token longer than 20 tag characters has no word boundary at
        // the 20-character cap, so the legacy parser leaves it in text.
        let long = format!("Task #{}", "a".repeat(21));
        let parsed = parse_task_input(&long, "");
        assert_eq!(parsed.text, long);
        assert_eq!(parsed.tag, "");

        // Whitespace/newline normalization before matching.
        let parsed = parse_task_input("Review #work\r\nnext", "");
        assert_eq!(parsed.text, "Review next");
        assert_eq!(parsed.tag, "work");
        let parsed = parse_task_input("  #Tag   Two  ", "  #Explicit  ");
        assert_eq!(parsed.text, "Two");
        assert_eq!(parsed.tag, "explicit");
    }

    #[test]
    fn legacy_parser_caps_like_the_model_but_new_input_reports_errors() {
        let long_text = "a".repeat(150);
        let parsed = parse_task_input(&long_text, "");
        assert_eq!(parsed.text.chars().count(), MAX_TASK_TEXT_CHARS);
        assert!(matches!(
            parse_new_task_input(&long_text, None),
            Err(StudyError::InvalidInput { field: "text", .. })
        ));

        let long_tag = "a".repeat(21);
        let parsed = parse_task_input("Task", &long_tag);
        assert_eq!(parsed.tag.chars().count(), MAX_TAG_CHARS);
        assert!(matches!(
            parse_new_task_input("Task", Some(&long_tag)),
            Err(StudyError::InvalidInput { field: "tag", .. })
        ));
    }

    #[test]
    fn new_input_validation_is_strict_and_never_truncates() {
        assert_eq!(
            validate_new_habit_name("  Read\n book ").unwrap(),
            "Read book"
        );
        assert!(validate_new_habit_name("   ").is_err());
        let max_name = "n".repeat(MAX_HABIT_NAME_CHARS);
        assert_eq!(validate_new_habit_name(&max_name).unwrap(), max_name);
        let too_long_name = "n".repeat(MAX_HABIT_NAME_CHARS + 1);
        assert!(matches!(
            validate_new_habit_name(&too_long_name),
            Err(StudyError::InvalidInput { field: "name", .. })
        ));
        // Imported over-long names may be submitted unchanged on rename.
        assert_eq!(
            validate_habit_rename(&too_long_name, &too_long_name).unwrap(),
            too_long_name
        );
        assert!(matches!(
            validate_habit_rename(&too_long_name, "short"),
            Err(StudyError::InvalidInput { field: "name", .. })
        ));
        // Over-long imported names with messy whitespace compare against
        // the normalized stored form rather than the raw stored text.
        let messy_name = format!("{}  \n\t {}", "h".repeat(35), "i".repeat(35));
        let normalized_messy = clean_text(&messy_name, None);
        assert_eq!(
            validate_habit_rename(&messy_name, &messy_name).unwrap(),
            normalized_messy
        );
        let changed_overlong = format!("{} {}", "x".repeat(40), "y".repeat(21));
        assert!(matches!(
            validate_habit_rename(&changed_overlong, &messy_name),
            Err(StudyError::InvalidInput { field: "name", .. })
        ));

        assert_eq!(
            normalize_new_tag("#Work Stuff").unwrap().as_deref(),
            Some("work-stuff")
        );
        assert_eq!(
            normalize_new_tag("  #Home ").unwrap().as_deref(),
            Some("home")
        );
        assert_eq!(normalize_new_tag("###").unwrap(), None);
        assert_eq!(normalize_new_tag("   ").unwrap(), None);
        assert!(matches!(
            normalize_new_tag("home!"),
            Err(StudyError::InvalidInput { field: "tag", .. })
        ));
        let max_tag = "t".repeat(MAX_TAG_CHARS);
        assert_eq!(
            normalize_new_tag(&max_tag).unwrap().as_deref(),
            Some(max_tag.as_str())
        );
        let too_long_tag = "t".repeat(MAX_TAG_CHARS + 1);
        assert!(matches!(
            normalize_new_tag(&too_long_tag),
            Err(StudyError::InvalidInput { field: "tag", .. })
        ));

        let max_text = "a".repeat(MAX_TASK_TEXT_CHARS);
        let input = parse_new_task_input(&format!("{max_text} #tag"), None).unwrap();
        assert_eq!(input.text, max_text);
        assert_eq!(input.tag.as_deref(), Some("tag"));
        let too_long_text = "a".repeat(MAX_TASK_TEXT_CHARS + 1);
        assert!(matches!(
            parse_new_task_input(&too_long_text, None),
            Err(StudyError::InvalidInput { field: "text", .. })
        ));
        assert!(matches!(
            parse_new_task_input("  #tag  ", None),
            Err(StudyError::InvalidInput { field: "text", .. })
        ));
        assert!(matches!(
            parse_new_task_input("Task", Some("bad!")),
            Err(StudyError::InvalidInput { field: "tag", .. })
        ));
        assert!(matches!(
            parse_new_task_input("Task", Some(&too_long_tag)),
            Err(StudyError::InvalidInput { field: "tag", .. })
        ));

        let input = parse_new_task_input("Review #inline", Some("Home")).unwrap();
        assert_eq!(input.text, "Review");
        assert_eq!(input.tag.as_deref(), Some("home"));
        let input = parse_new_task_input("Review #inline", Some("")).unwrap();
        assert_eq!(input.tag.as_deref(), Some("inline"));
    }

    #[test]
    fn edit_input_preserves_unchanged_imported_over_long_values() {
        let long_text = "x".repeat(MAX_TASK_TEXT_CHARS + 10);
        let long_tag = "t".repeat(MAX_TAG_CHARS + 3);
        let unchanged =
            parse_task_edit_input(&long_text, Some(&long_tag), &long_text, Some(&long_tag))
                .unwrap();
        assert_eq!(unchanged.text, long_text);
        assert_eq!(unchanged.tag.as_deref(), Some(long_tag.as_str()));

        // Changing the over-long text or tag is rejected.
        let changed_text = "y".repeat(MAX_TASK_TEXT_CHARS + 10);
        assert!(matches!(
            parse_task_edit_input(&changed_text, Some(&long_tag), &long_text, Some(&long_tag)),
            Err(StudyError::InvalidInput { field: "text", .. })
        ));
        let changed_tag = "u".repeat(MAX_TAG_CHARS + 3);
        assert!(matches!(
            parse_task_edit_input(&long_text, Some(&changed_tag), &long_text, Some(&long_tag)),
            Err(StudyError::InvalidInput { field: "tag", .. })
        ));

        // Messy-whitespace over-long imported text is allowed when its
        // normalized candidate matches the normalized stored text.
        let messy_text = format!("{}  \n\t {}", "m".repeat(70), "n".repeat(75));
        let unchanged_messy =
            parse_task_edit_input(&messy_text, Some(&long_tag), &messy_text, Some(&long_tag))
                .unwrap();
        assert_eq!(unchanged_messy.text, clean_text(&messy_text, None));
        assert_eq!(unchanged_messy.tag.as_deref(), Some(long_tag.as_str()));
        let changed_messy_text = format!("{} {}", "p".repeat(70), "q".repeat(76));
        assert!(matches!(
            parse_task_edit_input(
                &changed_messy_text,
                Some(&long_tag),
                &messy_text,
                Some(&long_tag)
            ),
            Err(StudyError::InvalidInput { field: "text", .. })
        ));

        // Normal edits still parse inline tags and explicit precedence.
        let edit = parse_task_edit_input("New text #fresh", None, "old", Some("old")).unwrap();
        assert_eq!(edit.text, "New text");
        assert_eq!(edit.tag.as_deref(), Some("fresh"));
        let edit = parse_task_edit_input("New text #fresh", Some("Home"), "old", None).unwrap();
        assert_eq!(edit.tag.as_deref(), Some("home"));
        // Clearing both text tag and explicit tag removes the tag.
        let edit = parse_task_edit_input("New text", Some(""), "old", Some("old")).unwrap();
        assert_eq!(edit.text, "New text");
        assert_eq!(edit.tag, None);
    }

    #[test]
    fn habit_streak_counts_through_today_or_from_yesterday() {
        let logs = dates(&["2026-01-01", "2026-01-02", "2026-01-03"]);
        assert_eq!(habit_streak(&logs, day("2026-01-03")).unwrap(), 3);
        // Today not done yet: streak still alive from yesterday.
        assert_eq!(habit_streak(&logs, day("2026-01-04")).unwrap(), 3);
        assert_eq!(habit_streak(&logs, day("2026-01-05")).unwrap(), 0);
        assert_eq!(
            habit_streak(&BTreeSet::new(), day("2026-01-01")).unwrap(),
            0
        );
    }

    #[test]
    fn habit_streak_handles_month_year_leap_and_created_date_gating() {
        let logs = dates(&["2025-12-30", "2025-12-31", "2026-01-01"]);
        assert_eq!(habit_streak(&logs, day("2026-01-01")).unwrap(), 3);
        let leap = dates(&["2024-02-28", "2024-02-29", "2024-03-01"]);
        assert_eq!(habit_streak(&leap, day("2024-03-01")).unwrap(), 3);

        // Created-date gating: a habit counts on/after creation, not
        // before it (while a backfilled completion still counts).
        let created = day("2026-01-02");
        assert!(!habit_expected_on(created, day("2026-01-01")));
        assert!(habit_expected_on(created, day("2026-01-02")));
        assert!(habit_expected_on(created, day("2026-01-03")));
    }

    #[test]
    fn habit_streak_is_capped_at_400_days() {
        let today = day("2026-06-01");
        let mut logs = BTreeSet::new();
        let mut cursor = today;
        for _ in 0..401 {
            logs.insert(cursor);
            cursor = cursor.add_days(-1).unwrap();
        }
        assert_eq!(habit_streak(&logs, today).unwrap(), MAX_HABIT_STREAK_DAYS);
    }
}
