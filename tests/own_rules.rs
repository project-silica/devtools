use devtools::rules::{Rule, check};
use std::path::Path;

#[test]
fn these_tools_keep_the_rules_they_check() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for rule in [Rule::Comments, Rule::Interpreters] {
        assert_eq!(check(rule, root, &[], &[]).unwrap(), Vec::<String>::new());
    }
}
