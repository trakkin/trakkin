use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue, header::COOKIE};

use crate::PublicUrl;

/// Browsers shorten the lifetime of a cookie to this.
pub const MAX_COOKIE_LIFETIME: Duration = Duration::from_secs(400 * 24 * 60 * 60);
const TOKEN_LENGTH: usize = 64;

/// Reads a cookie that holds a random token of 32 bytes in hexadecimal.
/// Anything else counts as missing.
pub fn token_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|header| header.to_str().ok())
        .flat_map(|header| header.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find(|(key, value)| {
            *key == name
                && value.len() == TOKEN_LENGTH
                && value.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
        .map(|(_, value)| value)
}

/// Builds the value of a `Set-Cookie` header for a token that only the server may read.
pub fn set_cookie(
    public_url: &PublicUrl,
    name: &str,
    token: &str,
    lifetime: Duration,
) -> HeaderValue {
    let path = match public_url.prefix() {
        "" => "/",
        prefix => prefix,
    };
    let seconds = lifetime.min(MAX_COOKIE_LIFETIME).as_secs();
    let secure = if public_url.secure_cookies() {
        "; Secure"
    } else {
        ""
    };
    format!("{name}={token}; Path={path}; HttpOnly; SameSite=Lax; Max-Age={seconds}{secure}")
        .try_into()
        .expect("cookie names and hexadecimal tokens are valid header text")
}

pub fn clear_cookie(public_url: &PublicUrl, name: &str) -> HeaderValue {
    set_cookie(public_url, name, "", Duration::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_token_counts_as_a_cookie() {
        let token = "0f".repeat(32);
        for (cookies, expected) in [
            (format!("session={token}"), Some(token.as_str())),
            (format!("session=short; session={token}"), Some(&token)),
            (format!("theme=dark; session={token} "), Some(&token)),
            (format!("old_session={token}"), None),
            (format!("session={}", "x".repeat(64)), None),
            ("session=".into(), None),
        ] {
            let headers = HeaderMap::from_iter([(COOKIE, cookies.parse().unwrap())]);
            assert_eq!(token_cookie(&headers, "session"), expected, "{cookies}");
        }
    }

    #[test]
    fn cookies_stay_on_the_public_url_and_expire() {
        let day = Duration::from_secs(24 * 60 * 60);
        let local = PublicUrl::parse("http://trakkin.lan/app").unwrap();
        assert_eq!(
            set_cookie(&local, "session", "0f", day),
            "session=0f; Path=/app; HttpOnly; SameSite=Lax; Max-Age=86400"
        );
        let public = PublicUrl::parse("https://trakkin.example").unwrap();
        assert_eq!(
            set_cookie(&public, "session", "0f", 1000 * day),
            "session=0f; Path=/; HttpOnly; SameSite=Lax; Max-Age=34560000; Secure"
        );
        assert_eq!(
            clear_cookie(&public, "session"),
            "session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0; Secure"
        );
    }
}
