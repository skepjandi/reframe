//! The autosave journal: an append-only log of the operations applied since the project file was
//! last saved. Each record is `<crc32 hex> <json>\n`; a crash can only truncate the final record,
//! which recovery detects and drops.
//!
//! The first record is a header carrying the CRC-32 of the saved `project.json` the operations
//! build on, so a journal left over from before a successful save is recognised as stale.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::op::Operation;
use crate::origin::Origin;

pub const MAX_JOURNAL_BYTES: u64 = 256 * 1024 * 1024;

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

static CRC_TABLE: [u32; 256] = crc_table();

/// CRC-32 (IEEE 802.3), as used by zip and PNG.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc = CRC_TABLE[((crc ^ u32::from(*byte)) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
enum Record {
    Header {
        base_crc: u32,
    },
    Op {
        op: Box<Operation>,
        #[serde(default, skip_serializing_if = "Origin::is_plain")]
        origin: Origin,
    },
}

/// An operation as it was logged.
#[derive(Debug, Clone, PartialEq)]
pub struct Logged {
    pub op: Operation,
    pub origin: Origin,
}

/// What a journal file held.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JournalContents {
    /// CRC-32 of the project file the operations apply to; `None` if the header is unreadable.
    pub base_crc: Option<u32>,
    pub ops: Vec<Logged>,
    /// The file ended in a partial or corrupt record that was dropped.
    pub damaged: bool,
}

pub struct Journal {
    file: File,
}

fn line(record: &Record) -> io::Result<Vec<u8>> {
    let json = serde_json::to_string(record).map_err(io::Error::other)?;
    Ok(format!("{:08x} {json}\n", crc32(json.as_bytes())).into_bytes())
}

impl Journal {
    /// Start a fresh journal (replacing any file at `path`) for operations on a project file whose
    /// CRC-32 is `base_crc`.
    pub fn create(path: &Path, base_crc: u32) -> io::Result<Journal> {
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)?;
        file.write_all(&line(&Record::Header { base_crc })?)?;
        file.sync_all()?;
        Ok(Journal { file })
    }

    /// Open an existing journal to append to.
    pub fn append_to(path: &Path) -> io::Result<Journal> {
        let file = OpenOptions::new().append(true).open(path)?;
        Ok(Journal { file })
    }

    pub fn append(&mut self, op: &Operation, origin: &Origin) -> io::Result<()> {
        let bytes = line(&Record::Op {
            op: Box::new(op.clone()),
            origin: origin.clone(),
        })?;
        self.file.write_all(&bytes)?;
        self.file.sync_data()
    }
}

/// Read a journal, stopping at the first damaged record.
pub fn read(path: &Path) -> io::Result<JournalContents> {
    let file = File::open(path)?;
    if file.metadata()?.len() > MAX_JOURNAL_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "journal too large",
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_JOURNAL_BYTES).read_to_end(&mut bytes)?;
    Ok(parse(&bytes))
}

pub(crate) fn parse(bytes: &[u8]) -> JournalContents {
    let mut contents = JournalContents::default();
    let mut rest = bytes;
    let mut first = true;
    while !rest.is_empty() {
        let Some(end) = rest.iter().position(|b| *b == b'\n') else {
            contents.damaged = true;
            break;
        };
        let (raw, after) = (&rest[..end], &rest[end + 1..]);
        rest = after;
        match decode(raw) {
            Some(Record::Header { base_crc }) if first => contents.base_crc = Some(base_crc),
            Some(Record::Op { op, origin }) if !first => {
                contents.ops.push(Logged { op: *op, origin });
            }
            _ => {
                contents.damaged = true;
                break;
            }
        }
        first = false;
    }
    contents
}

fn decode(raw: &[u8]) -> Option<Record> {
    let text = std::str::from_utf8(raw).ok()?;
    let (crc, json) = text.split_once(' ')?;
    let expected = u32::from_str_radix(crc, 16).ok()?;
    if crc.len() != 8 || crc32(json.as_bytes()) != expected {
        return None;
    }
    serde_json::from_str(json).ok()
}
