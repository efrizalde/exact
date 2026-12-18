//! Stateless native grants travel with the bytecode covered by the app digest (LLP 1209.001 D2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatelessGrants {
    pub clock: bool,
    pub crypto_random: bool,
}

impl StatelessGrants {
    pub const CLOCK: Self = Self {
        clock: true,
        crypto_random: false,
    };
    pub const CRYPTO_RANDOM: Self = Self {
        clock: false,
        crypto_random: true,
    };
    pub const BOTH: Self = Self {
        clock: true,
        crypto_random: true,
    };

    // Only granted apps carry the versioned section. A reader expecting plain
    // IBC rejects it at the end of the last Ibex section.
    const TAG: &[u8] = b"XG01";

    pub fn append_to(self, bytes: &mut Vec<u8>) {
        let flags = u8::from(self.clock) | (u8::from(self.crypto_random) << 1);
        if flags != 0 {
            bytes.extend_from_slice(Self::TAG);
            bytes.push(flags);
        }
    }

    pub fn decode(section: &[u8]) -> Option<Self> {
        if section.is_empty() {
            return Some(Self::default());
        }
        match section.strip_prefix(Self::TAG)? {
            [1] => Some(Self::CLOCK),
            [2] => Some(Self::CRYPTO_RANDOM),
            [3] => Some(Self::BOTH),
            _ => None,
        }
    }
}
