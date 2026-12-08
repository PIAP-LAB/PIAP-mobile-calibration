#[cfg(feature = "ui")]
mod ui;

#[cfg(feature = "ui")]
fn main() {
    dioxus::launch(ui::App);
}

#[cfg(not(feature = "ui"))]
fn main() {
    println!("Build with `--features desktop` or `--features mobile` to launch the UI.");
}
