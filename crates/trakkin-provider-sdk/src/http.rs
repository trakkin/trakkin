use std::time::{Duration, SystemTime};

use reqwest::{
    Response,
    header::{CONTENT_TYPE, HeaderMap, RETRY_AFTER},
};

pub async fn bounded_body<E: From<reqwest::Error>>(
    mut response: Response,
    limit: u64,
    too_large: E,
) -> Result<Vec<u8>, E> {
    if response
        .content_length()
        .is_some_and(|length| length > limit)
    {
        return Err(too_large);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() as u64 > limit - bytes.len() as u64 {
            return Err(too_large);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

pub fn content_type(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(CONTENT_TYPE)?.to_str().ok()?;
    Some(value.split(';').next()?.trim())
}

pub fn retry_after(headers: &HeaderMap, now: SystemTime) -> Option<Duration> {
    let value = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(seconds) = value.parse() {
        return Some(Duration::from_secs(seconds));
    }
    let deadline = httpdate::parse_http_date(value).ok()?;
    Some(deadline.duration_since(now).unwrap_or_default())
}

pub fn retry_after_seconds(headers: &HeaderMap, now: SystemTime) -> Option<u64> {
    let delay = retry_after(headers, now)?;
    // Truncating a date here lets the next request land in the same quota window.
    Some(
        delay
            .as_secs()
            .saturating_add(u64::from(delay.subsec_nanos() != 0)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_advice_rounds_up_only_when_the_consumer_needs_whole_seconds() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_millis(1_250);
        let mut headers = HeaderMap::new();
        headers.insert(
            RETRY_AFTER,
            "Thu, 01 Jan 1970 00:00:06 GMT".parse().unwrap(),
        );
        assert_eq!(
            retry_after(&headers, now),
            Some(Duration::from_millis(4750))
        );
        assert_eq!(retry_after_seconds(&headers, now), Some(5));
        assert_eq!(
            retry_after_seconds(&headers, now + Duration::from_secs(5)),
            Some(0)
        );
        headers.insert(RETRY_AFTER, "7".parse().unwrap());
        assert_eq!(retry_after_seconds(&headers, now), Some(7));
        headers.insert(RETRY_AFTER, "-1".parse().unwrap());
        assert_eq!(retry_after(&headers, now), None);
    }
}
