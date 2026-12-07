#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod win;

fn main() {
    #[cfg(windows)]
    {
        if let Err(err) = win::run() {
            let dir = stalcraft_trade::config::app_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join("crash.txt"), err);
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!("stalcraft-trade — это оверлей для Windows.");
        eprintln!("Сборка exe с Mac:");
        eprintln!("  cargo xwin build --release --target x86_64-pc-windows-msvc");
        std::process::exit(1);
    }
}
