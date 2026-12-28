//! Bounds-checked reading of event data.

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum DecodeError {
    #[error("the data ends too early")]
    Truncated,
    #[error("version {0} of this event is not known")]
    UnknownVersion(u8),
}

/// Reads fields in order. Every length is checked against what is left.
pub(crate) struct Reader<'a>(pub(crate) &'a [u8]);

impl<'a> Reader<'a> {
    pub(crate) fn take(&mut self, count: usize) -> Result<&'a [u8], DecodeError> {
        let (taken, rest) = self
            .0
            .split_at_checked(count)
            .ok_or(DecodeError::Truncated)?;
        self.0 = rest;
        Ok(taken)
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let (taken, rest) = self
            .0
            .split_first_chunk::<N>()
            .ok_or(DecodeError::Truncated)?;
        self.0 = rest;
        Ok(*taken)
    }

    pub(crate) fn u32(&mut self) -> Result<u32, DecodeError> {
        self.array().map(u32::from_le_bytes)
    }

    pub(crate) fn u64(&mut self) -> Result<u64, DecodeError> {
        self.array().map(u64::from_le_bytes)
    }

    /// A port in network byte order.
    pub(crate) fn port(&mut self) -> Result<u16, DecodeError> {
        self.array().map(u16::from_be_bytes)
    }

    /// UTF-16 text with a terminator.
    pub(crate) fn text(&mut self) -> Result<String, DecodeError> {
        let units: Vec<u16> = self
            .0
            .as_chunks()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|unit| *unit != 0)
            .collect();
        self.take(units.len() * 2 + 2)?;
        Ok(String::from_utf16_lossy(&units))
    }

    /// Text in the system's code page with a terminator.
    pub(crate) fn narrow_text(&mut self) -> Result<String, DecodeError> {
        let length = self
            .0
            .iter()
            .position(|byte| *byte == 0)
            .ok_or(DecodeError::Truncated)?;
        let text = String::from_utf8_lossy(self.take(length)?).into_owned();
        self.take(1)?;
        Ok(text)
    }

    /// A security identifier in its text form, such as `S-1-16-8192`.
    pub(crate) fn sid(&mut self) -> Result<String, DecodeError> {
        let [revision, count] = self.array()?;
        let authority = self
            .array::<6>()?
            .iter()
            .fold(0u64, |value, byte| value << 8 | u64::from(*byte));
        let mut text = format!("S-{revision}-{authority}");
        for _ in 0..count {
            text.push_str(&format!("-{}", self.u32()?));
        }
        Ok(text)
    }
}
