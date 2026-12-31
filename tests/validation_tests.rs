use blightfugue::RuntimeConfig;
mod common;

#[test]
fn validate_assertion_fail() {
    let mut rt = RuntimeConfig::default();
    rt.headless_mode = true;
    rt.integration_test = true;
    rt.script = Some("tests/assertion_fail.lua".to_string());
    let handle = common::start_blightfugue(rt);

    assert!(
        handle.join().unwrap().is_err(),
        "BlightFugue exited cleanly"
    );
}
