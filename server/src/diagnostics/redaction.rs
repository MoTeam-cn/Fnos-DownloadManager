//! Credential redaction for free-form diagnostics text.

use std::sync::LazyLock;

use regex_lite::{Captures, Regex};

static AUTH_HEADER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)\b(authorization|proxy-authorization|cookie|set-cookie|x-api-key|x-auth-token)\s*:\s*[^\r\n]+"##)
        .expect("valid auth header redaction regex")
});
static BEARER_RE: LazyLock<Regex> = LazyLock::new(|| {
    // A bearer token is either long (>= 20 chars) or short-ish but contains a digit; this keeps
    // ordinary prose such as "Bearer access JWT" readable while still catching real tokens.
    Regex::new(r##"(?i)\b(bearer)\s+([A-Za-z0-9._~+/=-]{20,}|[0-9A-Za-z._~+/=-]*[0-9][0-9A-Za-z._~+/=-]{5,})"##)
        .expect("valid bearer regex")
});
static JWT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"\beyJ[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}"##)
        .expect("valid jwt regex")
});
static MDL_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"\bmdl_[A-Za-z0-9_-]{12,}"##).expect("valid token regex"));
static PRIVATE_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r##"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----"##,
    )
    .expect("valid private key regex")
});
static QUOTED_KV_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)("?(?:access_token|refresh_token|id_token|client_secret|api_key|api-key|apikey|x-api-key|private_key|signing_key|rpc[-_]secret|rpcsecret|set-cookie|authorization|password|passwd|pwd|secret|token|cookie|session_id|sessionid|jwt)"?\s*[:=]\s*)("[^"]*"|'[^']*')"##)
        .expect("valid quoted key/value regex")
});
static UNQUOTED_KV_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)\b(password|passwd|pwd|secret|token|access_token|refresh_token|id_token|api_key|api-key|apikey|private_key|client_secret|authorization|cookie|set-cookie|rpc[-_]secret|rpcsecret|signing_key|session_id|sessionid|jwt)\s*([:=])(\s*)([^\s,;&"']+)"##)
        .expect("valid unquoted key/value regex")
});
static URL_USERINFO_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)\b([a-z][a-z0-9+.-]*://)[^/\s@'"<>]+@"##).expect("valid url userinfo regex")
});
static URL_QUERY_SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)([?&#](?:access_token|refresh_token|id_token|token|secret|password|passwd|pwd|api_key|apikey|api-key|key|auth|authorization|sign|signature|sig|code|session|sessionid|ticket|credential|rpc_secret|rpc-secret)=)[^&#\s"'<>]+"##)
        .expect("valid url query regex")
});

/// Redact credentials, tokens and sensitive URL parts from free-form text.
///
/// The function is suitable for repeated use (text is redacted before entering the ring and
/// again right before export). Ordinary diagnostics content such as file paths, versions and
/// non-sensitive URL query parameters is preserved.
pub fn redact_text(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut text = input.to_string();
    text = AUTH_HEADER_RE
        .replace_all(&text, |caps: &Captures<'_>| {
            format!(
                "{}: [REDACTED]",
                caps.get(1).map(|m| m.as_str()).unwrap_or("")
            )
        })
        .into_owned();
    text = BEARER_RE
        .replace_all(&text, |caps: &Captures<'_>| {
            format!(
                "{} [REDACTED]",
                caps.get(1).map(|m| m.as_str()).unwrap_or("")
            )
        })
        .into_owned();
    text = JWT_RE.replace_all(&text, "[REDACTED_JWT]").into_owned();
    text = MDL_TOKEN_RE
        .replace_all(&text, "[REDACTED_TOKEN]")
        .into_owned();
    text = PRIVATE_KEY_RE
        .replace_all(&text, "[REDACTED_PRIVATE_KEY]")
        .into_owned();
    text = QUOTED_KV_RE
        .replace_all(&text, |caps: &Captures<'_>| {
            let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let value = caps.get(2).map(|m| m.as_str()).unwrap_or("\"\"");
            let quote = if value.starts_with('\'') { "'" } else { "\"" };
            format!("{key}{quote}[REDACTED]{quote}")
        })
        .into_owned();
    text = UNQUOTED_KV_RE
        .replace_all(&text, |caps: &Captures<'_>| {
            let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let sep = caps.get(2).map(|m| m.as_str()).unwrap_or("=");
            let spaces = caps.get(3).map(|m| m.as_str()).unwrap_or("");
            format!("{key}{sep}{spaces}[REDACTED]")
        })
        .into_owned();
    text = URL_USERINFO_RE
        .replace_all(&text, |caps: &Captures<'_>| {
            format!(
                "{}[REDACTED]@",
                caps.get(1).map(|m| m.as_str()).unwrap_or("")
            )
        })
        .into_owned();
    text = URL_QUERY_SECRET_RE
        .replace_all(&text, |caps: &Captures<'_>| {
            format!(
                "{}[REDACTED]",
                caps.get(1).map(|m| m.as_str()).unwrap_or("")
            )
        })
        .into_owned();
    text
}
