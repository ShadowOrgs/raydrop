/// Only an exact classifier decision can enable workspace tools. Unknown or
/// verbose responses fall back to chat, rather than granting mutation tools.
pub fn selects_code(reply: &str) -> bool {
    reply.trim() == "CODE"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_requires_an_explicit_decision() {
        assert!(selects_code(" CODE\n"));
        for reply in ["CHAT", "", "code", "Use CODE", "CHAT\nCODE"] {
            assert!(!selects_code(reply));
        }
    }
}
