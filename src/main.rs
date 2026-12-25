// SPDX-License-Identifier: MPL-2.0
mod app;
mod camera;
mod printing;

fn main() -> cosmic::iced::Result {
    if !std::env::args().any(|arg| arg == "--applet") {
        cosmic::app::run::<app::App>(
            cosmic::app::Settings::default().size(cosmic::iced::Size::new(1080.0, 820.0)),
            true,
        )
    } else {
        cosmic::applet::run::<app::App>(false)
    }
}
