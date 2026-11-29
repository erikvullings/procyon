//! A minimal server-sent events parser: the `data:` of each event, which is where the streamable
//! HTTP transport carries JSON-RPC messages.

/// Collects text as it arrives and yields the data of each finished event.
#[derive(Default)]
pub(crate) struct SseParser {
    buffer: String,
}

impl SseParser {
    /// Adds a chunk; returns the data of every event it completed, in order.
    pub(crate) fn push(&mut self, chunk: &str) -> Vec<String> {
        self.buffer.push_str(&chunk.replace("\r\n", "\n"));
        let mut events = Vec::new();
        while let Some(end) = self.buffer.find("\n\n") {
            let event: String = self.buffer.drain(..end + 2).collect();
            let data: Vec<&str> = event
                .lines()
                .filter_map(|line| line.strip_prefix("data:"))
                .map(|data| data.strip_prefix(' ').unwrap_or(data))
                .collect();
            if !data.is_empty() {
                events.push(data.join("\n"));
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_split_across_chunks_and_comments_are_skipped() {
        let mut parser = SseParser::default();
        assert!(parser.push("data: {\"a\"").is_empty());
        assert_eq!(
            parser.push(":1}\n\n: keep-alive\n\nid: 2\ndata: second\r\n\r\n"),
            ["{\"a\":1}", "second"]
        );
    }

    #[test]
    fn several_data_lines_join_with_newlines() {
        let mut parser = SseParser::default();
        assert_eq!(parser.push("data: one\ndata: two\n\n"), ["one\ntwo"]);
    }
}
