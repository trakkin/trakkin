use std::time::{Duration, SystemTime};

use reqwest::{
    Response,
    header::{CONTENT_TYPE, HeaderMap, RETRY_AFTER},
};

use crate::control::{IMAGE_CONTENT_TYPES, model::Image};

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

pub async fn bounded_image<E: From<reqwest::Error>>(
    response: Response,
    limit: u64,
    too_large: E,
    invalid: E,
) -> Result<Image, E> {
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| IMAGE_CONTENT_TYPES.contains(&value.as_str()));
    let Some(content_type) = content_type else {
        return Err(invalid);
    };
    let content = bounded_body(response, limit, too_large).await?;
    if content.is_empty() {
        return Err(invalid);
    }
    Ok(Image {
        content,
        content_type,
    })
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
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    #[derive(Debug, PartialEq)]
    enum BodyError {
        Transport,
        TooLarge,
        Invalid,
    }

    impl From<reqwest::Error> for BodyError {
        fn from(_: reqwest::Error) -> Self {
            Self::Transport
        }
    }

    async fn response(raw: &'static [u8]) -> Response {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 4096];
            assert!(stream.read(&mut request).await.unwrap() > 0);
            stream.write_all(raw).await.unwrap();
        });
        let response = reqwest::get(format!("http://{address}")).await.unwrap();
        server.await.unwrap();
        response
    }

    #[tokio::test]
    async fn response_limits_cover_declared_and_chunked_bodies() {
        for raw in [
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n10\r\n0123456789abcdef\r\n10\r\n0123456789abcdef\r\n0\r\n\r\n"[..],
            b"HTTP/1.1 200 OK\r\nContent-Length: 32\r\n\r\n0123456789abcdef0123456789abcdef",
        ] {
            assert_eq!(
                bounded_body(response(raw).await, 16, BodyError::TooLarge).await,
                Err(BodyError::TooLarge)
            );
        }
    }

    #[tokio::test]
    async fn image_downloads_normalize_media_types_and_reject_error_pages() {
        let image =
            response(b"HTTP/1.1 200 OK\r\nContent-Type: Image/PNG; name=poster.png\r\n\r\nabc")
                .await;
        let image = bounded_image(image, 3, BodyError::TooLarge, BodyError::Invalid)
            .await
            .unwrap();
        assert_eq!(image.content_type, "image/png");
        assert_eq!(image.content, b"abc");
        let page = response(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\nlogin").await;
        assert!(matches!(
            bounded_image(page, 3, BodyError::TooLarge, BodyError::Invalid).await,
            Err(BodyError::Invalid)
        ));
    }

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
