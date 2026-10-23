//! Bounded MIME decoding and readable message bodies.
use super::*;

#[derive(Clone)]
pub(super) struct TextPart {
    pub(super) path: Vec<u32>,
    pub(super) is_html: bool,
    pub(super) octets: u32,
    pub(super) encoding: String,
    pub(super) charset: Option<String>,
}

fn attachment(common: &BodyContentCommon<'_>) -> bool {
    let named = |parameters: &imap_proto::types::BodyParams<'_>| {
        parameters.as_ref().is_some_and(|values| {
            values.iter().any(|(name, _)| {
                let name = name.to_ascii_lowercase();
                name == "name"
                    || name.starts_with("name*")
                    || name == "filename"
                    || name.starts_with("filename*")
            })
        })
    };
    named(&common.ty.params)
        || common.disposition.as_ref().is_some_and(|disposition| {
            !disposition.ty.eq_ignore_ascii_case("inline") || named(&disposition.params)
        })
}

// Find text sections in the email structure, skipping attachment sections.
pub(super) fn text_parts(structure: &BodyStructure<'_>, path: &[u32], output: &mut Vec<TextPart>) {
    if path.len() > 16 || output.len() >= 100 {
        return;
    }
    match structure {
        BodyStructure::Text { common, other, .. }
            if !attachment(common)
                && (common.ty.subtype.eq_ignore_ascii_case("plain")
                    || common.ty.subtype.eq_ignore_ascii_case("html")) =>
        {
            output.push(TextPart {
                path: if path.is_empty() {
                    vec![1]
                } else {
                    path.to_vec()
                },
                is_html: common.ty.subtype.eq_ignore_ascii_case("html"),
                octets: other.octets,
                encoding: match other.transfer_encoding {
                    ContentEncoding::QuotedPrintable => "quoted-printable",
                    ContentEncoding::Base64 => "base64",
                    ContentEncoding::EightBit => "8bit",
                    ContentEncoding::Binary => "binary",
                    ContentEncoding::SevenBit => "7bit",
                    ContentEncoding::Other(value) => value,
                }
                .to_owned(),
                charset: common.ty.params.as_ref().and_then(|values| {
                    values
                        .iter()
                        .find(|(key, _)| key.eq_ignore_ascii_case("charset"))
                        .map(|(_, value)| value.to_string())
                }),
            });
        }
        BodyStructure::Multipart { common, bodies, .. } if !attachment(common) => {
            for (index, body) in bodies.iter().take(100).enumerate() {
                let mut nested = path.to_vec();
                nested.push(index as u32 + 1);
                text_parts(body, &nested, output);
            }
        }
        // Attached messages and all non-text parts are deliberately ignored.
        _ => {}
    }
}

// Fetch limited header and text data without marking the message as read.
pub(super) fn read_message<T: Read + Write>(
    session: &mut imap::Session<T>,
    uid: u32,
) -> Result<Option<MailMessage>, String> {
    let metadata = session
        .uid_fetch(
            uid.to_string(),
            format!("(UID BODYSTRUCTURE BODY.PEEK[HEADER]<0.{MAX_HEADER_BYTES}>)"),
        )
        .map_err(|_| "Could not fetch IMAP message metadata".to_string())?;
    let Some(message) = metadata.iter().find(|message| message.uid == Some(uid)) else {
        // A message deleted between SEARCH and FETCH does not block the cursor.
        return Ok(None);
    };
    let header = message.header().unwrap_or_default();
    if header.len() > MAX_HEADER_BYTES
        || (header.len() == MAX_HEADER_BYTES && !header.ends_with(b"\r\n\r\n"))
    {
        return Err("IMAP server exceeded the requested header size limit".into());
    }
    let mut result = header_message(uid, header);
    let mut parts = Vec::new();
    if let Some(structure) = message.bodystructure() {
        text_parts(structure, &[], &mut parts);
    }
    // HTML alternatives often contain real destinations missing from text/plain.
    // Convert the HTML to inert text first, with a bounded plain-text fallback.
    let selected: Vec<_> = [true, false]
        .into_iter()
        .filter_map(|html| {
            parts
                .iter()
                .find(|part| part.is_html == html && part.octets > 0)
                .cloned()
        })
        .collect();
    drop(metadata);
    if selected.is_empty() {
        result.body = "[No readable text body. Attachments were not fetched.]".into();
        return Ok(Some(result));
    }
    for part in selected {
        let section = part
            .path
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(".");
        let content = session.uid_fetch(uid.to_string(), format!("(UID BODY.PEEK[{section}.MIME]<0.{MAX_HEADER_BYTES}> BODY.PEEK[{section}]<0.{MAX_BODY_BYTES}>)"))
            .map_err(|_| "Could not fetch IMAP text body".to_string())?;
        let Some(message) = content.iter().find(|message| message.uid == Some(uid)) else {
            return Ok(None);
        };
        let mime = message
            .section(&SectionPath::Part(
                part.path.clone(),
                Some(MessageSection::Mime),
            ))
            .unwrap_or_default();
        let body = message
            .section(&SectionPath::Part(part.path.clone(), None))
            .unwrap_or_default();
        if mime.len() > MAX_HEADER_BYTES || body.len() > MAX_BODY_BYTES {
            return Err("IMAP server exceeded the requested text size limit".into());
        }
        if let Ok(text) = decode_text_part(&part, mime, body) {
            if !text.trim().is_empty() {
                result.body = text;
                return Ok(Some(result));
            }
        }
    }
    result.body = "[Text body could not be decoded. Attachments were not fetched.]".into();
    Ok(Some(result))
}

// BODYSTRUCTURE remains authoritative when a server omits a part's MIME headers.
// Decode once from MIME metadata, never by guessing from text that resembles QP/base64.
pub(super) fn decode_text_part(
    part: &TextPart,
    mime: &[u8],
    body: &[u8],
) -> Result<String, String> {
    let headers = mailparse::parse_headers(mime)
        .map(|(h, _)| h)
        .unwrap_or_default();
    let encoding = headers
        .get_first_value("Content-Transfer-Encoding")
        .unwrap_or_else(|| part.encoding.clone())
        .trim()
        .to_ascii_lowercase();
    if !["quoted-printable", "base64", "7bit", "8bit", "binary"].contains(&encoding.as_str()) {
        return Err("unsupported transfer encoding".into());
    }
    let content_type = headers
        .get_first_value("Content-Type")
        .unwrap_or_else(|| format!("text/{}", if part.is_html { "html" } else { "plain" }));
    let parsed = mailparse::parse_content_type(&content_type);
    let charset = parsed
        .params
        .get("charset")
        .cloned()
        .or_else(|| part.charset.clone())
        .unwrap_or_else(|| "utf-8".into());
    if charset.contains(['\r', '\n', '"']) {
        return Err("invalid charset".into());
    }
    let truncated = part.octets as usize > body.len();
    let mut encoded = body.to_vec();
    if truncated && encoding == "quoted-printable" {
        if encoded.ends_with(b"=") {
            encoded.pop();
        } else if encoded.len() >= 2
            && encoded[encoded.len() - 2] == b'='
            && encoded[encoded.len() - 1].is_ascii_hexdigit()
        {
            encoded.truncate(encoded.len() - 2);
        }
    }
    if truncated && encoding == "base64" {
        encoded.retain(|b| !b.is_ascii_whitespace());
        encoded.truncate(encoded.len() / 4 * 4);
    }
    let mut raw=format!("Content-Type: text/plain; charset=\"{charset}\"\r\nContent-Transfer-Encoding: {encoding}\r\n\r\n").into_bytes();
    raw.extend_from_slice(&encoded);
    let mail = mailparse::parse_mail(&raw).map_err(|_| "invalid MIME")?;
    let mut decoded = mail
        .get_body_raw()
        .map_err(|_| "invalid transfer encoding")?;
    let decoder =
        encoding_rs::Encoding::for_label(charset.as_bytes()).ok_or("unsupported charset")?;
    if truncated && decoder == encoding_rs::UTF_8 {
        if let Err(error) = std::str::from_utf8(&decoded) {
            if error.error_len().is_none() {
                decoded.truncate(error.valid_up_to());
            }
        }
    }
    let (text, errors) = decoder.decode_without_bom_handling(&decoded);
    if errors {
        return Err("invalid charset data".into());
    }
    let text = if part.is_html {
        html_text(&text)
    } else {
        text.into_owned()
    };
    let mut excerpt: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(*c, '\n' | '\t' | '\r'))
        .collect();
    if truncated {
        excerpt.push_str("\n[Body excerpt truncated.]");
    }
    Ok(excerpt)
}

pub fn body_usable(message: &MailMessage) -> bool {
    !message
        .body
        .replace("[Body excerpt truncated.]", "")
        .trim()
        .is_empty()
        && !message.body.starts_with("[No readable text body.")
        && !message.body.starts_with("[Text body could not be decoded.")
        && !suspect_encoded_body(&message.body)
}
// Legacy cached messages may predate MIME metadata fallback. Do not decode them heuristically.
pub fn suspect_encoded_body(body: &str) -> bool {
    let bytes = body.as_bytes();
    let escaped = bytes
        .windows(3)
        .filter(|v| v[0] == b'=' && v[1].is_ascii_hexdigit() && v[2].is_ascii_hexdigit())
        .count();
    escaped >= 8 && escaped * 3 > bytes.len() / 2
}

// No HTML is rendered and no remote resources are requested.
// Turn HTML email into plain text suitable for summarizing or speaking.
pub(super) fn html_text(html: &str) -> String {
    let mut result = String::new();
    let mut remaining = html;
    let mut ignored: Option<String> = None;
    let mut anchor: Option<(usize, String)> = None;
    while !remaining.is_empty() {
        if remaining.starts_with("<!--") {
            remaining = remaining
                .find("-->")
                .map_or("", |end| &remaining[end + 3..]);
        } else if remaining.starts_with('<') {
            let Some(end) = html_tag_end(remaining) else {
                break;
            };
            let raw_tag = remaining[1..end].trim();
            let tag = remaining[1..end].trim().to_ascii_lowercase();
            let name = tag
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('/');
            if ignored.is_none() && name == "a" {
                anchor = html_href(raw_tag).map(|url| (result.len(), url));
            } else if ignored.is_none() && name == "/a" {
                if let Some((start, url)) = anchor.take() {
                    let label = result[start..].trim().replace(['[', ']'], "");
                    result.truncate(start);
                    if label.is_empty() || label == url {
                        result.push_str(&url);
                    } else {
                        result.push_str(&format!("[{label}](<{url}>)"));
                    }
                }
            }
            if ignored.is_none() && name == "img" {
                if let Some(alt) =
                    html_attribute(raw_tag, "alt").filter(|value| !value.trim().is_empty())
                {
                    result.push_str(&alt.replace(['[', ']'], ""));
                }
            }
            if matches!(name, "script" | "style" | "head") {
                ignored = Some(name.to_string());
            } else if ignored
                .as_ref()
                .is_some_and(|name| tag.starts_with(&format!("/{name}")))
            {
                ignored = None;
            } else if ignored.is_none()
                && matches!(
                    name,
                    "br" | "p" | "/p" | "div" | "/div" | "li" | "/li" | "tr" | "footer" | "/footer"
                )
            {
                result.push('\n');
            }
            remaining = &remaining[end + 1..];
        } else {
            let end = remaining.find('<').unwrap_or(remaining.len());
            if ignored.is_none() {
                result.push_str(&decode_entities(&remaining[..end]));
            }
            remaining = &remaining[end..];
        }
    }
    result
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn html_tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (index, ch) in text.char_indices().skip(1) {
        if Some(ch) == quote {
            quote = None;
        } else if quote.is_none() {
            if ch == '\'' || ch == '"' {
                quote = Some(ch);
            } else if ch == '>' {
                return Some(index);
            }
        }
    }
    None
}

fn html_href(tag: &str) -> Option<String> {
    let value = html_attribute(tag, "href")?;
    let url = reqwest::Url::parse(&value).ok()?;
    (matches!(url.scheme(), "http" | "https" | "mailto")
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(value)
}
fn html_attribute(tag: &str, attribute: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut at = 1;
    while at < bytes.len() {
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let start = at;
        while at < bytes.len() && !bytes[at].is_ascii_whitespace() && bytes[at] != b'=' {
            at += 1;
        }
        let name = &tag[start..at];
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if bytes.get(at) != Some(&b'=') {
            continue;
        }
        at += 1;
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let quote = bytes.get(at).copied().filter(|b| matches!(b, b'\'' | b'"'));
        if quote.is_some() {
            at += 1;
        }
        let start = at;
        while at < bytes.len()
            && if let Some(q) = quote {
                bytes[at] != q
            } else {
                !bytes[at].is_ascii_whitespace()
            }
        {
            at += 1;
        }
        let value = decode_entities(&tag[start..at]);
        if quote.is_some() {
            at += 1;
        }
        if name.eq_ignore_ascii_case(attribute) {
            return Some(value.trim().to_owned());
        }
    }
    None
}

pub(super) fn decode_entities(text: &str) -> String {
    let mut output = String::new();
    let mut rest = text;
    while let Some(index) = rest.find('&') {
        output.push_str(&rest[..index]);
        rest = &rest[index..];
        let Some(end) = rest.find(';').filter(|end| *end < 12) else {
            output.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            value if value.starts_with("#x") || value.starts_with("#X") => {
                u32::from_str_radix(&value[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            value if value.starts_with('#') => value[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        if let Some(character) = decoded {
            output.push(character);
        } else {
            output.push_str(&rest[..=end]);
        }
        rest = &rest[end + 1..];
    }
    output.push_str(rest);
    output
}
