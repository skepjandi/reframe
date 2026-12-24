//! What a font file says about itself.

/// Whether a project may hold a copy of the font, by the `fsType` of its `OS/2` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Embedding {
    Allowed,
    /// The licence does not allow the font in documents.
    Forbidden,
}

fn short(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

fn long(data: &[u8], at: usize) -> Option<usize> {
    let bytes = *data.get(at..)?.first_chunk()?;
    usize::try_from(u32::from_be_bytes(bytes)).ok()
}

/// Reads the licence bits of a font file; `None` when it is not a font.
pub fn embedding(data: &[u8]) -> Option<Embedding> {
    // A collection begins with where its fonts are.
    let font = match data.starts_with(b"ttcf") {
        true => data.get(long(data, 12)?..)?,
        false => data,
    };
    let tables = usize::from(short(font, 4)?);
    let (records, _) = font.get(12..)?.as_chunks::<16>();
    let table = records
        .iter()
        .take(tables)
        .find(|r| r.starts_with(b"OS/2"))?;
    let bits = short(data.get(long(table, 8)?..)?, 8)? & 0x000F;
    // "Restricted" counts only when nothing less strict is set.
    Some(match bits {
        0x0002 => Embedding::Forbidden,
        _ => Embedding::Allowed,
    })
}
