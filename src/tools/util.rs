use std::{borrow::Cow, env};

/// "~/blightfugue" => "/home/yourname/blightfugue"
pub fn expand_tilde(path: &'_ str) -> Cow<'_, str> {
    if let Some(sub_path) = path.strip_prefix('~') {
        Cow::from(env::var("HOME").expect("$HOME must be set") + sub_path)
    } else {
        Cow::from(path)
    }
}

#[cfg(test)]
mod util_tests {
    use super::*;

    #[test]
    fn homedir_expansion() {
        env::set_var("HOME", "/home/what");
        assert_eq!("/home/what/blightfugue", expand_tilde("~/blightfugue"));

        env::set_var("HOME", "/Users/cindi");
        assert_eq!(
            "/Users/cindi/blightfugue/data",
            expand_tilde("~/blightfugue/data")
        );

        assert_eq!("/leave/it/alone", expand_tilde("/leave/it/alone"));
        assert_eq!("/leave/~/alone", expand_tilde("/leave/~/alone"));
    }
}
