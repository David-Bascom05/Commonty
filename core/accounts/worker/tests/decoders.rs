// The Worker's small text formats with random and altered text: read or
// refused, never a panic, and nothing read that no key signed
use commonty_accounts_worker::{allowance, declared, held};
use ed25519_dalek::SigningKey;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRng, TestRunner};

fn runner(cases: u32) -> TestRunner {
    let config = Config { cases, failure_persistence: None, ..Config::default() };
    let rng = TestRng::deterministic_rng(config.rng_algorithm);
    TestRunner::new_with_rng(config, rng)
}

#[test]
fn whatever_text_arrives_is_read_or_refused() {
    let users = SigningKey::from_bytes(&[92; 32]).verifying_key();
    let text = prop_oneof![
        ".{0,500}",
        "[A-Za-z0-9_-]{0,420}",
        "[0-9]{6}\\.[0-9a-fA-F]{60,68}\\.[0-9a-f]{124,132}",
        "\\{\"boxes\": ?\\[(\\{\"name\": ?\"[a-z]{0,70}\", ?\"key\": ?\"[0-9a-f]{64}\", ?\"at\": ?[0-9]{1,21}, ?\"sig\": ?\"[0-9a-f]{128}\"\\},?){0,3}\\]\\}",
        "\\{\"fleet\": ?\"[0-9a-f]{64}\", ?\"serial\": ?[0-9]{1,21}, ?\"accounts\": ?\\[(\\{\"kind\": ?\"[a-z]{0,8}\", ?\"name\": ?\".{0,12}\", ?\"account\": ?\"[0-9a-f]{0,66}\"\\},?){0,3}\\]\\}",
    ];
    runner(4000)
        .run(&text, |t| {
            if let Some(token) = allowance::Token::parse(&t) {
                // one spelling: what is read is written as it was
                prop_assert_eq!(t.len(), 6 + 1 + 64 + 1 + 128);
                let month = format!("{:06}.", token.month);
                prop_assert!(t.starts_with(&month));
            }
            if let Some(listed) = allowance::parse_boxes(&t, &users.to_bytes()) {
                prop_assert!(listed.is_empty(), "a box listed that no key signed");
            }
            let _ = declared::File::parse(&t);
            prop_assert!(held::read_token(&users, &t).is_none(), "a link nobody signed");
            Ok(())
        })
        .unwrap();
}
