//! Reads the tables of a Windows executable. Every offset in the file is untrusted.

use std::io::{Read, Seek};

use rustraven_core::Timestamp;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ExecutableInfo, blocks::Blocks, executable};

/// The Windows loader accepts no more.
const MAX_SECTIONS: u16 = 96;
const MAX_LIBRARIES: u32 = 4096;
const MAX_FUNCTIONS: usize = 65_536;
const MAX_NAME: usize = 512;

const EXECUTE: u32 = 0x2000_0000;
const READ: u32 = 0x4000_0000;
const WRITE: u32 = 0x8000_0000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ExecutableAnalysis {
    pub info: ExecutableInfo,
    /// Written by the linker, and often a checksum instead of a time.
    pub linked_at: Timestamp,
    /// Where the program starts, relative to its beginning in memory. Zero for none.
    pub entry_point: u32,
    /// Loaded at a random address, which makes attacks harder.
    pub aslr: bool,
    /// Data cannot be run as code.
    pub dep: bool,
    /// Indirect calls are checked (control flow guard).
    pub cfg: bool,
    pub sections: Vec<Section>,
    pub imports: Vec<ImportedLibrary>,
    /// Functions offered to other programs by name.
    pub exports: Vec<String>,
    /// A table was damaged or larger than RustRaven reads.
    pub incomplete: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Section {
    pub name: String,
    /// Relative to the program's beginning in memory.
    pub address: u32,
    pub size_in_memory: u32,
    pub offset_in_file: u32,
    pub size_in_file: u32,
    pub readable: bool,
    pub writable: bool,
    pub executable: bool,
    /// From 0 for uniform to 8 for random content. `None` when nothing was measured.
    pub entropy: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ImportedLibrary {
    pub name: String,
    /// Loaded only when first used.
    pub delayed: bool,
    /// Functions without a name are shown by number, such as `#12`.
    pub functions: Vec<String>,
}

struct Image<R> {
    file: Blocks<R>,
    sections: Vec<Section>,
    wide: bool,
    incomplete: bool,
}

/// `None` when the file is not a Windows executable. Entropy is not filled in.
pub(crate) fn parse(source: &mut (impl Read + Seek)) -> Option<ExecutableAnalysis> {
    let info = executable::inspect(source).ok()??;
    let mut file = Blocks::new(source);
    let start = u64::from(file.u32(60)?);
    let optional = start + 24;
    let wide = match file.u16(optional)? {
        0x10B => false,
        0x20B => true,
        _ => return None,
    };
    let linked = file.u32(start + 8)?;
    let entry_point = file.u32(optional + 16)?;
    let characteristics = file.u16(optional + 70)?;
    let table = optional + u64::from(file.u16(start + 20)?);
    let directories = optional + if wide { 112 } else { 96 };
    let mut image = Image {
        file,
        sections: Vec::new(),
        wide,
        incomplete: info.sections > MAX_SECTIONS,
    };
    image.read_sections(table, info.sections.min(MAX_SECTIONS));
    let count = image.file.u32(directories - 4).unwrap_or(0);
    let mut directory = |number: u32| {
        let address = image.file.u32(directories + u64::from(number) * 8);
        address.filter(|address| number < count && *address != 0)
    };
    let (exports, imports, delayed) = (directory(0), directory(1), directory(13));
    let mut libraries = Vec::new();
    for (address, delayed) in [(imports, false), (delayed, true)] {
        if let Some(address) = address {
            image.read_imports(address, delayed, &mut libraries);
        }
    }
    let exports = exports.map_or_else(Vec::new, |address| image.read_exports(address));
    Some(ExecutableAnalysis {
        info,
        linked_at: Timestamp::from_micros(i64::from(linked) * 1_000_000),
        entry_point,
        aslr: characteristics & 0x40 != 0,
        dep: characteristics & 0x100 != 0,
        cfg: characteristics & 0x4000 != 0,
        sections: image.sections,
        imports: libraries,
        exports,
        incomplete: image.incomplete,
    })
}

impl<R: Read + Seek> Image<R> {
    fn read_sections(&mut self, table: u64, count: u16) {
        for index in 0..u64::from(count) {
            let Some(header) = self.file.bytes(table + index * 40, 40) else {
                self.incomplete = true;
                return;
            };
            let number = |at: usize| {
                let bytes = [header[at], header[at + 1], header[at + 2], header[at + 3]];
                u32::from_le_bytes(bytes)
            };
            let flags = number(36);
            self.sections.push(Section {
                name: text(&header[..8]),
                address: number(12),
                size_in_memory: number(8),
                offset_in_file: number(20),
                size_in_file: number(16),
                readable: flags & READ != 0,
                writable: flags & WRITE != 0,
                executable: flags & EXECUTE != 0,
                entropy: None,
            });
        }
    }

    /// Where an address in memory is stored in the file.
    fn offset(&self, address: u32) -> Option<u64> {
        self.sections.iter().find_map(|section| {
            let within = address.checked_sub(section.address)?;
            (within < section.size_in_file)
                .then(|| u64::from(section.offset_in_file) + u64::from(within))
        })
    }

    fn name(&mut self, address: u32) -> Option<String> {
        let offset = self.offset(address)?;
        let mut length = 32;
        loop {
            // Names near the end of the file are followed by less than this.
            let bytes = (0..=length)
                .rev()
                .step_by(8)
                .find_map(|l| self.file.bytes(offset, l))?;
            if bytes.contains(&0) || length >= MAX_NAME || bytes.len() < length {
                return Some(text(&bytes)).filter(|name| !name.is_empty());
            }
            length *= 4;
        }
    }

    fn read_imports(&mut self, address: u32, delayed: bool, libraries: &mut Vec<ImportedLibrary>) {
        // Positions of the library's name and its list of functions in one entry.
        let (size, name_at, list_at, other_list_at) = if delayed {
            (32, 4, 16, 12)
        } else {
            (20, 12, 0, 16)
        };
        for index in 0..MAX_LIBRARIES {
            let entry = self
                .offset(address)
                .map(|offset| offset + u64::from(index) * size);
            let mut field = |at: u64| self.file.u32(entry?.checked_add(at)?);
            let (Some(name), Some(list), Some(other)) =
                (field(name_at), field(list_at), field(other_list_at))
            else {
                self.incomplete = true;
                return;
            };
            if name == 0 {
                return;
            }
            let Some(name) = self.name(name) else {
                self.incomplete = true;
                return;
            };
            let functions = self.read_functions(if list == 0 { other } else { list }, libraries);
            libraries.push(ImportedLibrary {
                name,
                delayed,
                functions,
            });
        }
        self.incomplete = true;
    }

    fn read_functions(&mut self, list: u32, libraries: &[ImportedLibrary]) -> Vec<String> {
        let read: usize = libraries
            .iter()
            .map(|library| library.functions.len())
            .sum();
        let mut functions = Vec::new();
        let Some(start) = self.offset(list) else {
            self.incomplete = true;
            return functions;
        };
        let (size, by_number) = if self.wide {
            (8, 1 << 63)
        } else {
            (4, 1 << 31)
        };
        for index in 0..MAX_FUNCTIONS.saturating_sub(read) as u64 {
            let at = start + index * size;
            let entry = if self.wide {
                self.file.u64(at)
            } else {
                self.file.u32(at).map(u64::from)
            };
            let function = match entry {
                Some(0) => return functions,
                Some(entry) if entry & by_number != 0 => Some(format!("#{}", entry & 0xFFFF)),
                // The name follows a number of two bytes.
                Some(entry) => u32::try_from(entry)
                    .ok()
                    .and_then(|address| self.name(address.checked_add(2)?)),
                None => None,
            };
            let Some(function) = function else {
                self.incomplete = true;
                return functions;
            };
            functions.push(function);
        }
        self.incomplete = true;
        functions
    }

    fn read_exports(&mut self, address: u32) -> Vec<String> {
        let mut names = Vec::new();
        let header = self.offset(address);
        let mut field = |at: u64| self.file.u32(header?.checked_add(at)?);
        let (Some(count), Some(table)) = (field(24), field(32)) else {
            self.incomplete = true;
            return names;
        };
        if count == 0 {
            return names;
        }
        let table = self.offset(table);
        for index in 0..u64::from(count).min(MAX_FUNCTIONS as u64) {
            let address = table.and_then(|table| self.file.u32(table + index * 4));
            let Some(name) = address.and_then(|address| self.name(address)) else {
                self.incomplete = true;
                return names;
            };
            names.push(name);
        }
        self.incomplete |= count as usize > MAX_FUNCTIONS;
        names
    }
}

/// Up to the first null. Other unprintable characters are replaced.
fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).replace(char::is_control, "\u{FFFD}")
}

#[cfg(test)]
mod tests {
    use std::{io::Cursor, time::Instant};

    use super::*;

    fn windows_file(name: &str) -> Vec<u8> {
        let windows = std::env::var("SystemRoot").unwrap();
        std::fs::read(std::path::Path::new(&windows).join("System32").join(name)).unwrap()
    }

    #[test]
    fn tables_of_windows_files_are_read_completely() {
        let library = parse(&mut Cursor::new(windows_file("version.dll"))).unwrap();
        assert!(library.info.library && !library.incomplete);
        assert!(library.aslr && library.dep && library.cfg);
        for name in ["GetFileVersionInfoW", "VerQueryValueW"] {
            assert!(
                library.exports.iter().any(|export| export == name),
                "{name}"
            );
        }
        let code = library.sections.iter().find(|s| s.name == ".text").unwrap();
        assert!(code.executable && code.readable && !code.writable);

        let program = parse(&mut Cursor::new(windows_file("whoami.exe"))).unwrap();
        assert!(!program.incomplete && program.exports.is_empty());
        assert!(
            program
                .imports
                .iter()
                .all(|library| !library.functions.is_empty())
        );
        let all = || {
            program
                .imports
                .iter()
                .flat_map(|library| &library.functions)
        };
        assert!(all().any(|function| function == "GetTokenInformation"));
    }

    #[test]
    fn damaged_files_never_panic_or_take_long() {
        let original = windows_file("whoami.exe");
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut random = |below: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % below as u64) as usize
        };
        let sections = parse(&mut Cursor::new(&original)).unwrap().sections;
        let tables = sections.iter().find(|s| s.name == ".rdata").unwrap();
        let tables = tables.offset_in_file as usize..;
        let mut slowest = 0;
        for round in 0..4000 {
            let mut file = original.clone();
            for _ in 0..=random(12) {
                // Most of the structure is in the headers and in the read-only data.
                let at = match random(3) {
                    0 => random(1024),
                    1 => tables.start + random(file.len() - tables.start),
                    _ => random(file.len()),
                };
                file[at] = [0, 0xFF, random(256) as u8][random(3)];
            }
            if round % 4 == 0 {
                file.truncate(random(file.len()));
            }
            let started = Instant::now();
            parse(&mut Cursor::new(&file));
            slowest = slowest.max(started.elapsed().as_millis());
        }
        assert!(slowest < 5000, "{slowest} ms");
    }
}
