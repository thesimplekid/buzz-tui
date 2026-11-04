//! On-demand link previews for the message detail panel.
//!
//! Mirrors the desktop's SSRF policy: HTTPS only, no credentials, default
//! port, DNS resolution with private-range rejection, and requests pinned to
//! the resolved addresses so the host cannot re-resolve to an internal
//! address between the check and the connection. Redirects are followed
//! manually (max 3) and re-validated on every hop. Only the first 256 KiB of
//! an HTML response is read.

use std::net::IpAddr;
use std::time::Duration;

use buzz_core::network::is_private_ip;
use url::Url;

const MAX_REDIRECTS: usize = 3;
const MAX_PREVIEW_FETCH_BYTES: usize = 256 * 1024;
const MAX_TITLE_CHARS: usize = 180;
const MAX_DESCRIPTION_CHARS: usize = 280;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const DNS_RESOLUTION_TIMEOUT: Duration = Duration::from_secs(15);

/// Metadata shown in the message detail panel for one link.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LinkPreview {
    pub url: String,
    pub title: String,
    pub site_name: Option<String>,
    pub description: Option<String>,
}

/// Fetch and parse the preview metadata for one HTTPS URL.
pub async fn fetch(url: &str) -> Result<LinkPreview, String> {
    let mut current = Url::parse(url.trim()).map_err(|error| format!("invalid URL: {error}"))?;
    for _ in 0..=MAX_REDIRECTS {
        validate_https_url(&current)?;
        let response = send_request(&current).await?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| Url::parse(value).ok().or_else(|| current.join(value).ok()))
                .ok_or_else(|| "link preview redirect without location".to_string())?;
            current = location;
            continue;
        }
        if !response.status().is_success() {
            return Err(format!(
                "link preview request returned {}",
                response.status()
            ));
        }
        if !is_html_response(&response) {
            return Err("link preview target is not an HTML page".to_string());
        }
        let bytes = read_bytes_prefix(response).await?;
        let html = String::from_utf8_lossy(&bytes);
        let (title, site_name, description) = extract_link_preview_metadata(&html)
            .ok_or_else(|| "link preview target has no title".to_string())?;
        return Ok(LinkPreview {
            url: current.to_string(),
            title,
            site_name,
            description,
        });
    }
    Err("too many link preview redirects".to_string())
}

fn validate_https_url(url: &Url) -> Result<(), String> {
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return Err("link previews require an HTTPS URL without credentials".to_string());
    }
    if url.port().is_some_and(|port| port != 443) {
        return Err("link previews require the default HTTPS port".to_string());
    }
    Ok(())
}

async fn resolve_public_addresses(host: &str) -> Result<Vec<IpAddr>, String> {
    let addresses =
        tokio::time::timeout(DNS_RESOLUTION_TIMEOUT, tokio::net::lookup_host((host, 443)))
            .await
            .map_err(|_| "link preview DNS resolution timed out".to_string())?
            .map_err(|error| format!("link preview DNS resolution failed: {error}"))?
            .map(|address| address.ip())
            .collect::<Vec<_>>();

    if addresses.is_empty() {
        return Err("link preview DNS resolution returned no addresses".to_string());
    }
    if addresses.iter().any(is_private_ip) {
        return Err("link preview host resolved to a private or reserved address".to_string());
    }
    Ok(addresses)
}

async fn send_request(url: &Url) -> Result<reqwest::Response, String> {
    let host = url
        .host_str()
        .ok_or_else(|| "link preview URL has no host".to_string())?;
    let addresses = resolve_public_addresses(host).await?;
    let socket_addresses = addresses
        .into_iter()
        .map(|address| std::net::SocketAddr::new(address, 443))
        .collect::<Vec<_>>();
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .resolve_to_addrs(host, &socket_addresses)
        .build()
        .map_err(|error| format!("link preview client failed: {error}"))?;
    client
        .get(url.as_str())
        .header(
            reqwest::header::ACCEPT,
            "text/html,application/xhtml+xml;q=0.9",
        )
        .header(reqwest::header::USER_AGENT, "buzz-tui link preview")
        .send()
        .await
        .map_err(|error| format!("link preview request failed: {error}"))
}

fn is_html_response(response: &reqwest::Response) -> bool {
    response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            let mime = value.split(';').next().unwrap_or_default().trim();
            mime.eq_ignore_ascii_case("text/html")
                || mime.eq_ignore_ascii_case("application/xhtml+xml")
        })
        .unwrap_or(false)
}

async fn read_bytes_prefix(mut response: reqwest::Response) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(8192);
    while bytes.len() < MAX_PREVIEW_FETCH_BYTES {
        let chunk = response
            .chunk()
            .await
            .map_err(|error| format!("reading link preview failed: {error}"))?;
        let Some(chunk) = chunk else {
            break;
        };
        let remaining = MAX_PREVIEW_FETCH_BYTES - bytes.len();
        bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
    }
    Ok(bytes)
}

/// Extract `(title, site name, description)` from an HTML document.
fn extract_link_preview_metadata(html: &str) -> Option<(String, Option<String>, Option<String>)> {
    let title = extract_meta_content(html, "property", "og:title")
        .or_else(|| extract_meta_content(html, "name", "twitter:title"))
        .or_else(|| extract_title_tag(html))
        .and_then(|value| normalize_metadata_text(&value, MAX_TITLE_CHARS))?;
    let site_name = extract_meta_content(html, "property", "og:site_name")
        .and_then(|value| normalize_metadata_text(&value, MAX_TITLE_CHARS));
    let description = extract_meta_content(html, "property", "og:description")
        .or_else(|| extract_meta_content(html, "name", "twitter:description"))
        .and_then(|value| normalize_metadata_text(&value, MAX_DESCRIPTION_CHARS));
    Some((title, site_name, description))
}

fn extract_meta_content(html: &str, key_attr: &str, key_value: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(relative_start) = lower[search_from..].find("<meta") {
        let start = search_from + relative_start;
        let Some(relative_end) = lower[start..].find('>') else {
            break;
        };
        let end = start + relative_end + 1;
        let tag = &html[start..end];
        if attr_value(tag, key_attr).is_some_and(|value| value.eq_ignore_ascii_case(key_value)) {
            if let Some(content) = attr_value(tag, "content") {
                return Some(content);
            }
        }
        search_from = end;
    }
    None
}

fn extract_title_tag(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let content_start = start + lower[start..].find('>')? + 1;
    let content_end = content_start + lower[content_start..].find("</title>")?;
    Some(decode_html_entities(&html[content_start..content_end]))
}

fn attr_value(tag: &str, attr: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let attr = attr.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(relative_start) = lower[search_from..].find(&attr) {
        let name_start = search_from + relative_start;
        let name_end = name_start + attr.len();
        let before = lower[..name_start].chars().last();
        let after = lower[name_end..].chars().next();
        let has_name_boundary = !matches!(before, Some(c) if c.is_ascii_alphanumeric() || c == '-' || c == '_')
            && !matches!(after, Some(c) if c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if has_name_boundary {
            let rest = &tag[name_end..];
            let equals_offset = rest.find('=')?;
            let value = rest[equals_offset + 1..].trim_start();
            let quote = value.chars().next()?;
            if quote == '"' || quote == '\'' {
                let value_body = &value[quote.len_utf8()..];
                let value_end = value_body.find(quote)?;
                return Some(decode_html_entities(&value_body[..value_end]));
            }
            let value_end = value
                .find(|c: char| c.is_ascii_whitespace() || c == '>')
                .unwrap_or(value.len());
            return Some(decode_html_entities(&value[..value_end]));
        }
        search_from = name_end;
    }
    None
}

/// Collapse whitespace, decode entities and cap the length. Returns `None`
/// when nothing usable is left.
fn normalize_metadata_text(raw: &str, max_chars: usize) -> Option<String> {
    let normalized = decode_html_entities(raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if normalized.is_empty() {
        return None;
    }
    Some(normalized.chars().take(max_chars).collect())
}

fn decode_html_entities(value: &str) -> String {
    let mut decoded = value
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">");

    while let Some(start) = decoded.find("&#") {
        let Some(relative_end) = decoded[start..].find(';') else {
            break;
        };
        let end = start + relative_end + 1;
        let entity = &decoded[start + 2..end - 1];
        let parsed = entity
            .strip_prefix('x')
            .or_else(|| entity.strip_prefix('X'))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .or_else(|| entity.parse::<u32>().ok());
        let Some(ch) = parsed.and_then(char::from_u32) else {
            break;
        };
        decoded.replace_range(start..end, &ch.to_string());
    }
    decoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_open_graph_metadata() {
        let html = "<html><head>\
            <meta property=\"og:title\" content=\"Hello & World\">\
            <meta property=\"og:site_name\" content=\"Example\">\
            <meta name=\"twitter:description\" content=\"A   description\">\
            </head><body>x</body></html>";
        assert_eq!(
            extract_link_preview_metadata(html),
            Some((
                "Hello & World".to_string(),
                Some("Example".to_string()),
                Some("A description".to_string())
            ))
        );
    }

    #[test]
    fn falls_back_to_title_tag_and_twitter_cards() {
        let html = "<head><title>Plain title</title>\
            <meta name=\"twitter:title\" content=\"Twitter first\"></head>";
        assert_eq!(
            extract_link_preview_metadata(html),
            Some(("Twitter first".to_string(), None, None))
        );
        let html = "<head><title>Plain&#32;title</title></head>";
        assert_eq!(
            extract_link_preview_metadata(html),
            Some(("Plain title".to_string(), None, None))
        );
    }

    #[test]
    fn rejects_pages_without_usable_titles() {
        assert_eq!(extract_link_preview_metadata("<html></html>"), None);
        // Whitespace-only titles normalize to nothing.
        assert_eq!(extract_link_preview_metadata("<title>   </title>"), None);
    }

    #[test]
    fn caps_metadata_lengths() {
        let long = "x".repeat(400);
        let html = format!("<title>{long}</title>");
        let (title, _, _) = extract_link_preview_metadata(&html).unwrap();
        assert_eq!(title.chars().count(), MAX_TITLE_CHARS);
    }

    #[test]
    fn attr_values_respect_name_boundaries() {
        let tag = "<meta data-og:title=\"wrong\" property=\"og:title\" content=\"right\">";
        assert_eq!(attr_value(tag, "property"), Some("og:title".to_string()));
        assert_eq!(attr_value(tag, "content"), Some("right".to_string()));
        assert_eq!(attr_value(tag, "data-og:title"), Some("wrong".to_string()));
    }

    #[test]
    fn decodes_numeric_entities() {
        assert_eq!(decode_html_entities("&#65;&#x27;"), "A'".to_string());
        // Unterminated entities are left alone instead of looping.
        assert_eq!(decode_html_entities("&#65"), "&#65".to_string());
    }

    #[test]
    fn https_validation_rejects_credentials_and_ports() {
        let url = Url::parse("https://example.com").unwrap();
        assert!(validate_https_url(&url).is_ok());
        let url = Url::parse("https://user:pass@example.com").unwrap();
        assert!(validate_https_url(&url).is_err());
        let url = Url::parse("https://example.com:8443").unwrap();
        assert!(validate_https_url(&url).is_err());
        let url = Url::parse("http://example.com").unwrap();
        assert!(validate_https_url(&url).is_err());
    }
}
