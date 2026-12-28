use std::net::IpAddr;

/// A range of addresses such as `10.0.0.0/8`, or a single address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Network {
    bits: u128,
    mask: u128,
    v6: bool,
}

impl Network {
    pub fn parse(text: &str) -> Result<Self, String> {
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text, None),
        };
        let address: IpAddr = address.trim().parse().map_err(|_| {
            format!("`{text}` is not a network. Write it like 10.0.0.0/8 or 2001:db8::/32.")
        })?;
        let (bits, v6) = bits(address);
        let width: u32 = if v6 { 128 } else { 32 };
        let prefix = match prefix {
            None => width,
            Some(text) => text
                .trim()
                .parse()
                .ok()
                .filter(|p| *p <= width)
                .ok_or_else(|| format!("The number after `/` must be 0 to {width}."))?,
        };
        let mask = u128::MAX.checked_shl(width - prefix).unwrap_or(0);
        Ok(Self {
            bits: bits & mask,
            mask,
            v6,
        })
    }

    /// `text` is one address or several separated by commas. One inside is enough.
    pub fn contains(&self, text: &str) -> bool {
        text.split(',')
            .filter_map(|part| part.trim().split('%').next()?.parse::<IpAddr>().ok())
            .map(|address| bits(address.to_canonical()))
            .any(|(bits, v6)| v6 == self.v6 && bits & self.mask == self.bits)
    }
}

fn bits(address: IpAddr) -> (u128, bool) {
    match address {
        IpAddr::V4(address) => (u32::from(address).into(), false),
        IpAddr::V6(address) => (address.into(), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn membership() {
        let inside = |network: &str, text: &str| Network::parse(network).unwrap().contains(text);
        assert!(inside("10.0.0.0/8", "10.255.0.1"));
        assert!(!inside("10.0.0.0/8", "11.0.0.1"));
        assert!(inside("10.1.2.3/8", "10.9.9.9"));
        assert!(inside("0.0.0.0/0", "192.0.2.1") && !inside("0.0.0.0/0", "::1"));
        assert!(inside("192.0.2.7", "192.0.2.7") && !inside("192.0.2.7", "192.0.2.8"));
        assert!(inside("192.0.2.0/24", "::ffff:192.0.2.7"));
        assert!(inside("fe80::/10", "fe80::1%12") && inside("::/0", "::1"));
        assert!(inside("192.0.2.0/24", "198.51.100.1, 192.0.2.4"));
        assert!(!inside("192.0.2.0/24", "") && !inside("192.0.2.0/24", "text"));
    }

    #[test]
    fn mistakes_are_explained() {
        assert!(Network::parse("10.0.0/8").unwrap_err().contains("like"));
        assert!(
            Network::parse("10.0.0.0/33")
                .unwrap_err()
                .contains("0 to 32")
        );
        assert!(Network::parse("::/129").unwrap_err().contains("0 to 128"));
    }
}
