use std::io::{self, BufRead, Read, Write};
use std::time::Duration;

use super::{
    ReadError, Request, MAX_BODY, MAX_HEADERS, MAX_HEADER_BYTES, MAX_REQUEST_LINE, METHODS,
};

// Tests use a short idle timeout; real servers keep keep-alive connections open.
#[cfg(test)]
pub(crate) const IDLE_TIMEOUT: Duration = Duration::from_millis(300);
#[cfg(not(test))]
pub(crate) const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const READ_TIMEOUT: Duration = Duration::from_millis(500);
pub(crate) const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

fn trim_eol(line: &mut Vec<u8>) {
    if line.last() == Some(&b'\n') {
        line.pop();
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
}

fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// Read one line without ever buffering more than `limit` bytes.
fn read_line<R: BufRead>(
    r: &mut R,
    limit: usize,
    too_long: u16,
) -> Result<Option<Vec<u8>>, ReadError> {
    let mut buf = Vec::new();
    let n = r
        .by_ref()
        .take(limit as u64 + 1)
        .read_until(b'\n', &mut buf)
        .map_err(|_| ReadError::Closed)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > limit {
        return Err(ReadError::Reject(
            too_long,
            "request line or header is too long",
        ));
    }
    if buf.last() != Some(&b'\n') {
        return Err(ReadError::Closed); // the peer stopped mid-line
    }
    Ok(Some(buf))
}

/// A parsed request line and headers, before the body is read.
pub(super) struct Head {
    pub(super) method: String,
    pub(super) target: String,
    pub(super) headers: Vec<(String, String)>,
    pub(super) content_length: usize,
    pub(super) keep_alive: bool,
}

impl Head {
    pub(super) fn into_request(self, body: Vec<u8>) -> Request {
        Request {
            method: self.method,
            target: self.target,
            headers: self.headers,
            body,
            keep_alive: self.keep_alive,
        }
    }
}

/// Parse the request line and headers. Stops before the body.
pub(super) fn read_head<R: BufRead>(r: &mut R) -> Result<Head, ReadError> {
    use ReadError::{Closed, Reject};

    let mut line = read_line(r, MAX_REQUEST_LINE, 414)?.ok_or(Closed)?;
    trim_eol(&mut line);
    if line.is_empty() {
        // One empty line before the request line is allowed (RFC 9112, 2.2).
        line = read_line(r, MAX_REQUEST_LINE, 414)?.ok_or(Closed)?;
        trim_eol(&mut line);
    }
    let text = std::str::from_utf8(&line).map_err(|_| Reject(400, "malformed request line"))?;
    let mut parts = text.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Reject(400, "malformed request line"));
    };
    if method.is_empty() || !method.bytes().all(is_tchar) {
        return Err(Reject(400, "malformed request method"));
    }
    if !METHODS.contains(&method) {
        return Err(Reject(501, "this HTTP method is not supported"));
    }
    if !(target.starts_with('/') || target == "*") || target.bytes().any(|b| b < 0x21 || b == 0x7f)
    {
        return Err(Reject(400, "malformed request target"));
    }
    let http11 = match version {
        "HTTP/1.1" => true,
        "HTTP/1.0" => false,
        _ => return Err(Reject(505, "only HTTP/1.0 and HTTP/1.1 are supported")),
    };

    let mut headers: Vec<(String, String)> = Vec::new();
    let mut total = 0usize;
    let mut content_length: Option<usize> = None;
    let (mut close, mut keep) = (false, false);
    loop {
        let mut raw = read_line(r, MAX_HEADER_BYTES, 431)?.ok_or(Closed)?;
        trim_eol(&mut raw);
        if raw.is_empty() {
            break;
        }
        total += raw.len() + 2;
        if total > MAX_HEADER_BYTES || headers.len() >= MAX_HEADERS {
            return Err(Reject(431, "the request headers are too large"));
        }
        let text = std::str::from_utf8(&raw).map_err(|_| Reject(400, "malformed header"))?;
        let Some((name, value)) = text.split_once(':') else {
            return Err(Reject(400, "malformed header"));
        };
        // A name with spaces, or a continuation line, is a classic smuggling vector.
        if name.is_empty() || !name.bytes().all(is_tchar) {
            return Err(Reject(400, "malformed header name"));
        }
        let value = value.trim_matches(|c| c == ' ' || c == '\t');
        if value.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f) {
            return Err(Reject(400, "malformed header value"));
        }
        let lname = name.to_ascii_lowercase();
        match lname.as_str() {
            "content-length" => {
                if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(Reject(400, "invalid Content-Length"));
                }
                // Digits that do not fit in usize are certainly over the limit.
                let n: usize = value
                    .parse()
                    .map_err(|_| Reject(413, "the request body is too large"))?;
                if content_length.is_some_and(|prev| prev != n) {
                    return Err(Reject(400, "conflicting Content-Length headers"));
                }
                content_length = Some(n);
            }
            "transfer-encoding" => {
                // Not implemented. Rejecting also blocks Content-Length + chunked smuggling.
                return Err(Reject(501, "Transfer-Encoding is not supported"));
            }
            "connection" => {
                for token in value.split(',') {
                    match token.trim().to_ascii_lowercase().as_str() {
                        "close" => close = true,
                        "keep-alive" => keep = true,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        headers.push((lname, value.to_string()));
    }

    let len = content_length.unwrap_or(0);
    if len > MAX_BODY {
        return Err(Reject(413, "the request body is too large"));
    }
    Ok(Head {
        method: method.to_string(),
        target: target.to_string(),
        headers,
        content_length: len,
        keep_alive: if http11 { !close } else { keep && !close },
    })
}

pub(crate) fn read_request<R: BufRead>(r: &mut R) -> Result<Request, ReadError> {
    let head = read_head(r)?;
    let len = head.content_length;
    // Read incrementally: a lying Content-Length must not allocate memory up front.
    let mut body = Vec::with_capacity(len.min(64 * 1024));
    let got = r
        .by_ref()
        .take(len as u64)
        .read_to_end(&mut body)
        .map_err(|_| ReadError::Closed)?;
    if got != len {
        return Err(ReadError::Closed); // the client disconnected mid-body
    }
    Ok(head.into_request(body))
}

pub(crate) fn status_text(code: i64) -> &'static str {
    match code {
        100 => "Continue",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        413 => "Payload Too Large",
        414 => "URI Too Long",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        505 => "HTTP Version Not Supported",
        _ => match code / 100 {
            1 => "Informational",
            2 => "Success",
            3 => "Redirect",
            4 => "Client Error",
            _ => "Server Error",
        },
    }
}

/// A handler-controlled content type must not be able to inject header lines.
fn safe_content_type(raw: &[u8]) -> &str {
    match std::str::from_utf8(raw) {
        Ok(s) if !s.is_empty() && s.bytes().all(|b| (0x20..0x7f).contains(&b)) => s,
        _ => "text/plain; charset=utf-8",
    }
}

/// Write one response with a single `write_all` for small bodies (one packet).
pub(crate) fn write_response<W: Write>(
    out: &mut W,
    status: i64,
    content_type: &[u8],
    body: &[u8],
    keep_alive: bool,
    head_only: bool,
) -> io::Result<()> {
    // A handler can return any int; an invalid status line would break the client.
    let status = if (100..=599).contains(&status) {
        status
    } else {
        500
    };
    let no_body = status < 200 || status == 204 || status == 304;
    let mut head = Vec::with_capacity(160);
    write!(head, "HTTP/1.1 {status} {}\r\n", status_text(status))?;
    if !no_body {
        write!(
            head,
            "Content-Type: {}\r\n",
            safe_content_type(content_type)
        )?;
        write!(head, "Content-Length: {}\r\n", body.len())?;
    }
    write!(
        head,
        "Connection: {}\r\n\r\n",
        if keep_alive { "keep-alive" } else { "close" }
    )?;
    if no_body || head_only {
        return out.write_all(&head);
    }
    if body.len() <= 16 * 1024 {
        head.extend_from_slice(body);
        out.write_all(&head)
    } else {
        out.write_all(&head)?;
        out.write_all(body)
    }
}
