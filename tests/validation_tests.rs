use blightmud::RuntimeConfig;
mod common;

#[test]
fn validate_assertion_fail() {
    let mut rt = RuntimeConfig::default();
    rt.headless_mode = true;
    rt.integration_test = true;
    rt.script = Some("tests/assertion_fail.lua".to_string());
    let handle = common::start_blightmud(rt);

    assert!(handle.join().unwrap().is_err(), "Blightmud exited cleanly");
}
