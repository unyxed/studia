//! Secret-safe text handling for reports, logs, and user-facing errors.
//!
//! Legacy import reads user-controlled JSON: URLs may embed credentials,
//! web sources may carry passwords, and arbitrary strings may be very long
//! or contain control characters. Anything derived from such input that
//! crosses into a report or an error message must pass through here first.
//! Passwords are never imported at all (see the importer), and this module
//! is the second line of defence: credential-bearing URLs have their
//! userinfo replaced or removed, secret-looking query parameters are
//! masked, and previews are truncated on character boundaries.

/// Maximum length of a user-derived value embedded in an error or report.
pub const ERROR_PREVIEW_MAX: usize = 80;

/// Split `url` into (prefix, authority, rest) when it has an authority
/// component: `scheme://authority…`, protocol-relative `//authority…`, or
/// scheme-less `user:pass@authority…`. `None` otherwise (plain paths,
/// bare hosts, and email-like `user@host` without a password or slashes
/// are not treated as credential URLs).
fn split_url(url: &str) -> Option<(&str, &str, &str)> {
    if let Some(scheme_end) = url.find("://") {
        let after_scheme = &url[scheme_end + 3..];
        let authority_end = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        return Some((
            &url[..scheme_end + 3],
            &after_scheme[..authority_end],
            &after_scheme[authority_end..],
        ));
    }
    if let Some(after_slashes) = url.strip_prefix("//") {
        let authority_end = after_slashes
            .find(['/', '?', '#'])
            .unwrap_or(after_slashes.len());
        return Some((
            "//",
            &after_slashes[..authority_end],
            &after_slashes[authority_end..],
        ));
    }
    // Scheme-less credentials: a `user:pass@host` authority head (up to
    // the first `/`, `?`, or `#`) with a `:` before the `@`.
    let head_end = url.find(['/', '?', '#']).unwrap_or(url.len());
    let head = &url[..head_end];
    let at = head.rfind('@')?;
    if head[..at].contains(':') && !head.contains(char::is_whitespace) {
        return Some(("", head, &url[head_end..]));
    }
    None
}

/// Whether a query/fragment parameter name looks secret-bearing.
/// Case-insensitive substring match (safe side: `access_token`,
/// `PassWord`, `apiKey`, `auth`, even `monkey` are masked — a false
/// positive only hides a value, never leaks one).
fn is_secret_param(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["pass", "secret", "token", "auth", "key"]
        .iter()
        .any(|needle| lower.contains(needle))
}

fn redact_query(query: &str) -> String {
    query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((name, _value)) if is_secret_param(name) => format!("{name}=***"),
            _ => pair.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// Redact one URL for display: any userinfo in the authority becomes `***`
/// (`https://user:pass@host/path` -> `https://***@host/path`) and
/// secret-looking query parameters are masked. The result still identifies
/// the resource without exposing credentials.
#[must_use]
pub fn redact_url(url: &str) -> String {
    let Some((prefix, authority, rest)) = split_url(url) else {
        return url.to_owned();
    };
    let host = match authority.rfind('@') {
        Some(at) => format!("***@{}", &authority[at + 1..]),
        None => authority.to_owned(),
    };
    let rest = redact_rest(rest);
    format!("{prefix}{host}{rest}")
}

/// Mask secret parameters in the query and (when it looks like
/// `key=value` pairs) the fragment of a URL's post-authority rest.
fn redact_rest(rest: &str) -> String {
    match rest.split_once('?') {
        Some((path, query)) => match query.split_once('#') {
            Some((q, fragment)) => {
                format!("{path}?{}#{}", redact_query(q), redact_fragment(fragment))
            }
            None => format!("{path}?{}", redact_query(query)),
        },
        None => match rest.split_once('#') {
            Some((path, fragment)) => format!("{path}#{}", redact_fragment(fragment)),
            None => rest.to_owned(),
        },
    }
}

fn redact_fragment(fragment: &str) -> String {
    if fragment.contains('=') {
        redact_query(fragment)
    } else {
        fragment.to_owned()
    }
}

fn kept_params(params: &str) -> Vec<&str> {
    params
        .split('&')
        .filter(|pair| {
            !pair
                .split_once('=')
                .is_some_and(|(name, _)| is_secret_param(name))
        })
        .collect()
}

/// Strip credentials from a URL for storage: userinfo is removed entirely
/// (`https://user:pass@host/path` -> `https://host/path`) and secret-looking
/// query parameters are dropped. Stored values must never carry plaintext
/// credentials, even redacted placeholders.
#[must_use]
pub fn strip_url_credentials(url: &str) -> String {
    let Some((prefix, authority, rest)) = split_url(url) else {
        return url.to_owned();
    };
    let host = match authority.rfind('@') {
        Some(at) => &authority[at + 1..],
        None => authority,
    };
    let rest = strip_rest(rest);
    format!("{prefix}{host}{rest}")
}

/// Drop secret parameters from the query and (when it looks like
/// `key=value` pairs) the fragment of a URL's post-authority rest.
fn strip_rest(rest: &str) -> String {
    match rest.split_once('?') {
        Some((path, query)) => {
            let (q, fragment) = match query.split_once('#') {
                Some((q, fragment)) => (q, Some(fragment)),
                None => (query, None),
            };
            let mut out = path.to_owned();
            let kept = kept_params(q);
            if !kept.is_empty() {
                out.push('?');
                out.push_str(&kept.join("&"));
            }
            if let Some(fragment) = fragment {
                out.push_str(&strip_fragment_suffix(fragment));
            }
            out
        }
        None => match rest.split_once('#') {
            Some((path, fragment)) => format!("{path}{}", strip_fragment_suffix(fragment)),
            None => rest.to_owned(),
        },
    }
}

fn strip_fragment_suffix(fragment: &str) -> String {
    if fragment.contains('=') {
        let kept = kept_params(fragment);
        if kept.is_empty() {
            String::new()
        } else {
            format!("#{}", kept.join("&"))
        }
    } else {
        format!("#{fragment}")
    }
}

/// Redact credential-bearing URLs and secret query parameters anywhere in
/// free text, token by token. Ordinary prose is returned unchanged.
#[must_use]
pub fn redact_text(text: &str) -> String {
    if !text.contains("://") && !text.contains('=') && !text.contains('@') {
        return text.to_owned();
    }
    text.split_inclusive(char::is_whitespace)
        .map(|token| {
            // URLs can be followed by punctuation or quoting in messages.
            let trimmed_end = token.trim_end_matches(|c: char| {
                matches!(c, '"' | '\'' | ')' | ']' | ',' | ';' | '>' | '…' | '·')
            });
            let suffix = &token[trimmed_end.len()..];
            let core = trimmed_end.trim_start_matches(|c: char| {
                matches!(c, '"' | '\'' | '(' | '[' | '<' | ':' | '=')
            });
            let leading = &trimmed_end[..trimmed_end.len() - core.len()];
            if split_url(core).is_some() {
                format!("{leading}{}{suffix}", redact_url(core))
            } else if core.contains('=') {
                match core.split_once('=') {
                    Some((name, _)) if is_secret_param(name.trim()) => {
                        format!("{leading}{name}=***{suffix}")
                    }
                    _ => token.to_owned(),
                }
            } else {
                token.to_owned()
            }
        })
        .collect()
}

/// Make arbitrary user input safe to embed in an error/report message:
/// redact credentials, collapse whitespace/control characters, truncate to
/// `max_chars` characters (on a char boundary), and mark truncation.
///
/// # Panics
///
/// Never panics; `max_chars == 0` yields just the ellipsis marker.
#[must_use]
pub fn truncate_for_error(text: &str, max_chars: usize) -> String {
    let redacted = redact_text(text);
    let collapsed: String = redacted
        .chars()
        .map(|c| {
            if c.is_control() || c.is_whitespace() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = collapsed.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let keep = max_chars.saturating_sub(1);
    let truncated: String = collapsed.chars().take(keep).collect();
    format!("{truncated}…")
}

/// Default-length error preview ([`ERROR_PREVIEW_MAX`]).
#[must_use]
pub fn error_preview(text: &str) -> String {
    truncate_for_error(text, ERROR_PREVIEW_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_urls_are_redacted_and_stripped() {
        let url = "https://fixture-user:fixture-pass@example.invalid/private-toc/";
        assert_eq!(redact_url(url), "https://***@example.invalid/private-toc/");
        assert_eq!(
            strip_url_credentials(url),
            "https://example.invalid/private-toc/"
        );
        assert!(!redact_url(url).contains("fixture-pass"));
        assert!(!strip_url_credentials(url).contains("fixture-user"));
    }

    #[test]
    fn plain_urls_and_at_signs_in_paths_are_untouched() {
        assert_eq!(
            redact_url("https://example.invalid/a@b/page"),
            "https://example.invalid/a@b/page"
        );
        assert_eq!(
            redact_url("https://www.youtube.com/watch?v=vid00000001"),
            "https://www.youtube.com/watch?v=vid00000001"
        );
        assert_eq!(redact_url("/nonexistent/file.mkv"), "/nonexistent/file.mkv");
    }

    #[test]
    fn secret_query_parameters_are_masked_and_dropped() {
        let url = "https://example.invalid/x?token=abc123&keep=1";
        let redacted = redact_url(url);
        assert!(redacted.contains("token=***"), "{redacted}");
        assert!(redacted.contains("keep=1"), "{redacted}");
        assert!(!redacted.contains("abc123"), "{redacted}");
        let stripped = strip_url_credentials(url);
        assert_eq!(stripped, "https://example.invalid/x?keep=1");
    }

    #[test]
    fn free_text_redaction_covers_embedded_urls_and_assignments() {
        let text = "failed for https://user:pass@example.invalid/wiki (password=hunter2) retry";
        let out = redact_text(text);
        assert!(!out.contains("pass@"), "{out}");
        assert!(!out.contains("hunter2"), "{out}");
        assert!(out.contains("https://***@example.invalid/wiki"), "{out}");
    }

    #[test]
    fn previews_truncate_on_boundaries_and_collapse_controls() {
        let long = "word ".repeat(60);
        let preview = error_preview(&long);
        assert!(preview.chars().count() <= ERROR_PREVIEW_MAX, "{preview}");
        assert!(preview.ends_with('…'), "{preview}");

        let messy = "a\nb\tc\0d  e";
        assert_eq!(truncate_for_error(messy, 80), "a b c d e");

        // Multibyte characters are never split.
        let unicode = "héllo wörld ".repeat(30);
        let preview = truncate_for_error(&unicode, 10);
        assert_eq!(preview.chars().count(), 10);
        assert!(preview.ends_with('…'));
    }

    #[test]
    fn scheme_less_and_protocol_relative_credentials_are_handled() {
        assert_eq!(
            redact_url("user:pass@example.invalid/wiki"),
            "***@example.invalid/wiki"
        );
        assert_eq!(
            strip_url_credentials("user:pass@example.invalid/wiki"),
            "example.invalid/wiki"
        );
        assert_eq!(
            redact_url("//user:pass@example.invalid/wiki"),
            "//***@example.invalid/wiki"
        );
        assert_eq!(
            strip_url_credentials("//user:pass@example.invalid/wiki"),
            "//example.invalid/wiki"
        );
        // Bare emails and plain hosts are not credential URLs.
        assert_eq!(
            redact_url("someone@example.invalid"),
            "someone@example.invalid"
        );
        assert_eq!(
            redact_url("//example.invalid/wiki"),
            "//example.invalid/wiki"
        );
        // Free text with a scheme-less credential URL is redacted too.
        let out = redact_text("failed for user:pass@example.invalid/wiki today");
        assert!(!out.contains("pass@"), "{out}");
        assert!(out.contains("***@example.invalid/wiki"), "{out}");
    }

    #[test]
    fn fragment_tokens_are_masked_and_stripped() {
        let url = "https://example.invalid/page?keep=1#access_token=abc123&section=2";
        let redacted = redact_url(url);
        assert!(redacted.contains("access_token=***"), "{redacted}");
        assert!(redacted.contains("section=2"), "{redacted}");
        assert!(!redacted.contains("abc123"), "{redacted}");
        assert_eq!(
            strip_url_credentials(url),
            "https://example.invalid/page?keep=1#section=2"
        );
        // Fragment without a query, and opaque anchor fragments.
        assert_eq!(
            strip_url_credentials("https://example.invalid/p#token=xyz"),
            "https://example.invalid/p"
        );
        assert_eq!(
            redact_url("https://example.invalid/p#chapter-1"),
            "https://example.invalid/p#chapter-1"
        );
        // Bare fragment assignment in prose.
        let out = redact_text("redirected to #refresh_token=sekret now");
        assert!(!out.contains("sekret"), "{out}");
        assert!(out.contains("#refresh_token=***"), "{out}");
    }

    #[test]
    fn secret_param_matching_is_broad_and_case_insensitive() {
        for url in [
            "https://example.invalid/x?API_KEY=abc123",
            "https://example.invalid/x?AccessToken=abc123",
            "https://example.invalid/x?PassWord=abc123",
            "https://example.invalid/x?auth=abc123",
            "https://example.invalid/x?mysecret=abc123",
        ] {
            let redacted = redact_url(url);
            assert!(!redacted.contains("abc123"), "{url} -> {redacted}");
            assert!(!strip_url_credentials(url).contains("abc123"), "{url}");
        }
    }

    #[test]
    fn short_plain_text_is_unchanged() {
        assert_eq!(error_preview("main:Missing Course"), "main:Missing Course");
        assert_eq!(truncate_for_error("", 80), "");
        assert_eq!(truncate_for_error("x", 0), "…");
    }
}
