use std::collections::VecDeque;
use std::net::SocketAddr;
use std::time::{Duration, SystemTime};

use crate::request::Request;

const MAX_RECORDS: usize = 10_000;
const MAX_BYTES: usize = 32 * 1024 * 1024;

/// One request and everything that came back for it.
#[derive(Clone, Debug)]
pub struct Record {
    pub id: u64,
    pub started: SystemTime,
    pub request: Request,
    pub payload: Vec<u8>,
    /// Empty while waiting.
    pub reply: Option<Reply>,
}

#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub local: Option<SocketAddr>,
    pub remote: Option<SocketAddr>,
    pub bytes_sent: usize,
    pub received: Vec<u8>,
    pub first_response: Option<Duration>,
    pub duration: Duration,
    pub events: Vec<Event>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Event {
    pub at: Duration,
    pub text: String,
}

impl Record {
    fn size(&self) -> usize {
        let received = self.reply.as_ref().map_or(0, |reply| reply.received.len());
        let fields = self.request.iso8583.iter().flat_map(|m| &m.fields);
        let typed = self.request.payload.len() + fields.map(|f| f.value.len()).sum::<usize>();
        typed + self.payload.len() + received
    }
}

/// Kept in memory only. The oldest records go first when a limit is reached.
#[derive(Default)]
pub struct Log {
    records: VecDeque<Record>,
    last_id: u64,
    bytes: usize,
}

impl Log {
    /// Records a request as it is sent and returns its number.
    pub fn start(&mut self, request: Request, payload: Vec<u8>) -> u64 {
        self.last_id += 1;
        let record = Record {
            id: self.last_id,
            started: SystemTime::now(),
            request,
            payload,
            reply: None,
        };
        self.bytes += record.size();
        self.records.push_back(record);
        self.drop_oldest();
        self.last_id
    }

    /// Adds the reply to its request. Does nothing if the log was cleared.
    pub fn finish(&mut self, id: u64, reply: Reply) {
        if let Ok(index) = self.records.binary_search_by_key(&id, |record| record.id) {
            self.bytes += reply.received.len();
            self.records[index].reply = Some(reply);
            self.drop_oldest();
        }
    }

    pub fn get(&self, id: u64) -> Option<&Record> {
        let index = self.records.binary_search_by_key(&id, |record| record.id);
        index.ok().map(|index| &self.records[index])
    }

    pub fn records(&self) -> impl DoubleEndedIterator<Item = &Record> {
        self.records.iter()
    }

    pub fn clear(&mut self) {
        self.records.clear();
        self.bytes = 0;
    }

    fn drop_oldest(&mut self) {
        while self.records.len() > MAX_RECORDS || self.bytes > MAX_BYTES {
            let Some(record) = self.records.pop_front() else {
                break;
            };
            self.bytes -= record.size();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(received: &[u8]) -> Reply {
        Reply {
            received: received.into(),
            ..Reply::default()
        }
    }

    #[test]
    fn replies_stay_with_their_request_in_any_order() {
        let mut log = Log::default();
        let first = log.start(Request::default(), b"one".into());
        let second = log.start(Request::default(), b"two".into());
        log.finish(second, reply(b"to two"));
        log.finish(first, reply(b"to one"));

        for (id, sent, received) in [(first, "one", "to one"), (second, "two", "to two")] {
            let record = log.get(id).unwrap();
            assert_eq!(record.payload, sent.as_bytes());
            assert_eq!(record.reply.as_ref().unwrap().received, received.as_bytes());
        }
    }

    #[test]
    fn a_reply_after_clearing_is_ignored() {
        let mut log = Log::default();
        let id = log.start(Request::default(), Vec::new());
        log.clear();
        log.finish(id, reply(b"late"));
        assert_eq!(log.records().count(), 0);
        assert_eq!(log.start(Request::default(), Vec::new()), id + 1);
    }

    #[test]
    fn both_limits_drop_the_oldest() {
        let mut log = Log::default();
        for _ in 0..MAX_RECORDS + 5 {
            log.start(Request::default(), Vec::new());
        }
        assert_eq!(log.records().count(), MAX_RECORDS);
        assert_eq!(log.records().next().unwrap().id, 6);

        let id = log.start(Request::default(), Vec::new());
        log.finish(id, reply(&vec![0; MAX_BYTES]));
        log.start(Request::default(), vec![0]);
        assert_eq!(log.records().count(), 1);
        assert_eq!(log.bytes, 1);
    }
}
