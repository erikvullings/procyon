//! Placeholder for the `sendril` command-line agent. It does one thing: say what this is.

const MESSAGE: &str = "\
sendril 0.0.1 is a placeholder release.

The command-line coding agent is planned on top of the sendril-agent, sendril-llm and
sendril-mcp crates (the agent harness extracted from Procyon). It does not exist yet.

Project: https://github.com/erikvullings/procyon
";

fn main() {
    print!("{MESSAGE}");
}

#[cfg(test)]
mod tests {
    use super::MESSAGE;

    #[test]
    fn the_message_says_it_is_a_placeholder() {
        assert!(MESSAGE.contains("placeholder"));
        assert!(MESSAGE.contains("sendril-agent"));
    }
}
