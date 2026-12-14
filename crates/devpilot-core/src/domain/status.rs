use serde::Serialize;

/// The single status vocabulary used across every screen (INFORMATION_ARCHITECTURE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Health {
    Ok,
    Missing,
    Unknown,
    Attention,
    Error,
}

impl Health {
    /// The worse of two states (Error > Attention > Unknown > Missing > Ok).
    pub fn worst(self, other: Health) -> Health {
        self.max(other)
    }
}

#[cfg(test)]
mod tests {
    use super::Health;

    #[test]
    fn worst_prefers_errors_then_attention() {
        assert_eq!(Health::Ok.worst(Health::Attention), Health::Attention);
        assert_eq!(Health::Error.worst(Health::Attention), Health::Error);
        assert_eq!(Health::Missing.worst(Health::Ok), Health::Missing);
    }
}
