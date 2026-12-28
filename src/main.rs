#![deny(unsafe_code)]

mod app;

mod ui {
    slint::include_modules!();
}

use slint::ComponentHandle;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> Result<(), slint::PlatformError> {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("sanecho {VERSION}");
        return Ok(());
    }

    let window = ui::MainWindow::new()?;
    slint::set_xdg_app_id("sanecho")?;
    window.set_version(VERSION.into());
    let app = app::App::start(&window);
    window.run()?;
    app.remember();
    Ok(())
}
