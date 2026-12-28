use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom},
};

const BLOCK: u64 = 64 * 1024;
/// 32 MB. The headers and tables of ordinary programs need a small part of this.
const MAX_BLOCKS: usize = 512;

/// Reads small pieces anywhere in a file, with a limit on memory and reads that a damaged
/// or hostile file cannot exceed.
pub(crate) struct Blocks<R> {
    source: R,
    blocks: HashMap<u64, Vec<u8>>,
}

impl<R: Read + Seek> Blocks<R> {
    pub(crate) fn new(source: R) -> Self {
        Self {
            source,
            blocks: HashMap::new(),
        }
    }

    /// `None` past the end of the file, on errors, and beyond the limit.
    pub(crate) fn bytes(&mut self, offset: u64, length: usize) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        while bytes.len() < length {
            let at = offset.checked_add(bytes.len() as u64)?;
            let block = self.block(at / BLOCK)?;
            let rest = block
                .get((at % BLOCK) as usize..)
                .filter(|r| !r.is_empty())?;
            bytes.extend_from_slice(&rest[..rest.len().min(length - bytes.len())]);
        }
        Some(bytes)
    }

    fn block(&mut self, number: u64) -> Option<&[u8]> {
        if !self.blocks.contains_key(&number) {
            if self.blocks.len() == MAX_BLOCKS {
                return None;
            }
            self.source.seek(SeekFrom::Start(number * BLOCK)).ok()?;
            let mut block = Vec::new();
            (&mut self.source)
                .take(BLOCK)
                .read_to_end(&mut block)
                .ok()?;
            self.blocks.insert(number, block);
        }
        self.blocks.get(&number).map(Vec::as_slice)
    }

    pub(crate) fn u16(&mut self, offset: u64) -> Option<u16> {
        Some(u16::from_le_bytes(self.bytes(offset, 2)?.try_into().ok()?))
    }

    pub(crate) fn u32(&mut self, offset: u64) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(offset, 4)?.try_into().ok()?))
    }

    pub(crate) fn u64(&mut self, offset: u64) -> Option<u64> {
        Some(u64::from_le_bytes(self.bytes(offset, 8)?.try_into().ok()?))
    }
}
