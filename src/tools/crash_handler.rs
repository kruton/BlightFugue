use std::{env, panic};

use human_panic::metadata;

pub fn register_panic_hook(headless: bool) {
    panic::set_hook(Box::new(move |panic_info| {
        let meta = metadata!();

        let file_path = if let Some(path_buf) = human_panic::handle_dump(&meta, panic_info) {
            path_buf.to_string_lossy().into_owned()
        } else {
            "<Unable to create dump file>".to_string()
        };

        if !headless {
            crate::ui::Terminal::restore();
        }

        println!("\x1b[31m");
        print!("BlightFugue crashed. No report was sent.\r\n");
        print!("Review the crash log for private data before sharing.\r\n");
        print!("Project: https://github.com/kruton/BlightFugue\r\n");
        print!("Crash log: {file_path}\r\nError: {panic_info}\r\n");
        println!("\x1b[0m");
        std::process::exit(1);
    }));
}
