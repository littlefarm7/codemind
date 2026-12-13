//! Minimal Server-Sent Events decoder over a byte stream.

use futures::{Stream, StreamExt};

#[derive(Debug, Clone, PartialEq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

/// Incremental decoder: feed bytes, get complete events.
#[derive(Default)]
pub struct SseDecoder {
    buf: String,
    event: Option<String>,
    data: Vec<String>,
}

impl SseDecoder {
    pub fn feed(&mut self, chunk: &str) -> Vec<SseEvent> {
        self.buf.push_str(chunk);
        let mut out = vec![];
        while let Some(pos) = self.buf.find('\n') {
            let line: String = self.buf.drain(..=pos).collect();
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                if !self.data.is_empty() || self.event.is_some() {
                    out.push(SseEvent { event: self.event.take(), data: self.data.join("\n") });
                    self.data.clear();
                }
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (field, value) = match line.split_once(':') {
                Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
                None => (line, ""),
            };
            match field {
                "event" => self.event = Some(value.to_string()),
                "data" => self.data.push(value.to_string()),
                _ => {}
            }
        }
        out
    }

    pub fn finish(&mut self) -> Option<SseEvent> {
        if !self.buf.is_empty() {
            let rest = std::mem::take(&mut self.buf);
            let mut evs = self.feed(&(rest + "\n"));
            if let Some(e) = evs.pop() {
                return Some(e);
            }
        }
        if self.data.is_empty() {
            None
        } else {
            Some(SseEvent { event: self.event.take(), data: std::mem::take(&mut self.data).join("\n") })
        }
    }
}

/// Turn an HTTP response into a stream of SSE events.
pub fn sse_stream(resp: reqwest::Response) -> impl Stream<Item = anyhow::Result<SseEvent>> + Send {
    let bytes = resp.bytes_stream();
    futures::stream::unfold(
        (bytes, SseDecoder::default(), std::collections::VecDeque::new(), Vec::<u8>::new(), false),
        |(mut bytes, mut dec, mut queue, mut pending, mut ended)| async move {
            loop {
                if let Some(ev) = queue.pop_front() {
                    return Some((Ok(ev), (bytes, dec, queue, pending, ended)));
                }
                if ended {
                    return None;
                }
                match bytes.next().await {
                    Some(Ok(chunk)) => {
                        pending.extend_from_slice(&chunk);
                        // Only decode complete UTF-8 prefixes.
                        let valid = match std::str::from_utf8(&pending) {
                            Ok(_) => pending.len(),
                            Err(e) => e.valid_up_to(),
                        };
                        let text = String::from_utf8_lossy(&pending[..valid]).to_string();
                        pending.drain(..valid);
                        queue.extend(dec.feed(&text));
                    }
                    Some(Err(e)) => {
                        ended = true;
                        return Some((Err(anyhow::anyhow!("stream error: {e}")), (bytes, dec, queue, pending, ended)));
                    }
                    None => {
                        ended = true;
                        queue.extend(dec.finish());
                    }
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decodes_split_events() {
        let mut d = SseDecoder::default();
        assert!(d.feed("data: {\"a\":").is_empty());
        let e = d.feed("1}\n\nevent: x\ndata: y\n\n: comment\n");
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].data, "{\"a\":1}");
        assert_eq!(e[1].event.as_deref(), Some("x"));
        assert_eq!(d.feed("data: z").len(), 0);
        assert_eq!(d.finish().unwrap().data, "z");
    }
}
