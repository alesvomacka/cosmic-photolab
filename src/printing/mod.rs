// SPDX-License-Identifier: MPL-2.0
mod cups;
mod render;

use crate::app::Message;
use cosmic::{
    iced::{Length, advanced::image::Handle},
    prelude::*,
    widget,
};
use render::{Batch, LAYOUTS, PAPERS};
use std::{collections::HashMap, path::PathBuf, sync::Arc};

#[derive(Default)]
pub struct Print {
    batch: Batch,
    copies: u8,
    page: usize,
    preview: Option<Handle>,
    sheet: Option<Arc<image::RgbaImage>>,
    rendering: bool,
    dirty: bool,
    scanning: bool,
    choosing: bool,
    submitting: bool,
    printers: Vec<String>,
    selected: Option<usize>,
    print_gamma: HashMap<String, u32>,
    status: String,
}
#[derive(Debug, Clone)]
pub enum Event {
    Refresh,
    Queues(Vec<String>),
    Select(usize),
    Add,
    Added(Result<Vec<PathBuf>, String>),
    Clear,
    Remove(usize),
    Paper(usize),
    Rotate,
    Layout(usize),
    Gap(u32),
    Fill(bool),
    Mono(bool),
    Borderless(bool),
    Exposure(i32),
    Contrast(i32),
    PrintGamma(u32),
    Copies(u8),
    Page(usize),
    Rendered(Result<Arc<image::RgbaImage>, String>),
    Submit,
    Done(Result<String, String>),
}
type Work = Task<cosmic::Action<Message>>;
impl Print {
    pub fn new() -> Self {
        Self {
            copies: 1,
            ..Default::default()
        }
    }
    fn printer(&self) -> Option<&String> {
        self.selected.and_then(|i| self.printers.get(i))
    }
    // Gamma in hundredths. The CP1500 preset is a starting point for dark prints.
    fn gamma(&self) -> u32 {
        let Some(printer) = self.printer() else {
            return 100;
        };
        self.print_gamma.get(printer).copied().unwrap_or_else(|| {
            let name = printer.to_ascii_lowercase();
            if name.contains("selphy") && name.contains("cp1500") {
                150
            } else {
                100
            }
        })
    }

    pub fn update(&mut self, event: Event) -> Work {
        use Event::*;
        match event {
            Done(result) => {
                self.submitting = false;
                self.status = result.unwrap_or_else(|e| format!("Print failed · {e}"));
                return Task::none();
            }
            _ if self.submitting => return Task::none(),
            Refresh => {
                if self.scanning {
                    return Task::none();
                }
                self.scanning = true;
                return cosmic::task::future(async {
                    Message::Print(Queues(
                        tokio::task::spawn_blocking(cups::printers)
                            .await
                            .unwrap_or_default(),
                    ))
                });
            }
            Queues(list) => {
                self.scanning = false;
                self.selected = self
                    .printer()
                    .and_then(|p| list.iter().position(|q| q == p))
                    .or_else(|| {
                        list.iter()
                            .position(|q| q.to_ascii_lowercase().contains("selphy"))
                    });
                self.printers = list;
                return Task::none();
            }
            Select(i) => {
                self.selected = Some(i);
                return Task::none();
            }
            Add => {
                if self.choosing {
                    return Task::none();
                }
                self.choosing = true;
                return cosmic::task::future(async {
                    use cosmic::dialog::file_chooser::{self, open::Dialog};
                    Message::Print(Added(
                        match Dialog::new()
                            .title("Add photos · JPEG or PNG")
                            .open_files()
                            .await
                        {
                            Ok(files) => files
                                .urls()
                                .iter()
                                .map(|u| {
                                    u.to_file_path()
                                        .map_err(|_| "Choose local photos.".to_owned())
                                })
                                .collect(),
                            Err(file_chooser::Error::Cancelled) => Ok(vec![]),
                            Err(e) => Err(e.to_string()),
                        },
                    ))
                });
            }
            Added(result) => {
                self.choosing = false;
                match result {
                    Ok(files) if files.is_empty() => return Task::none(),
                    Ok(files) => {
                        self.page = self.batch.files.len() / self.batch.per_page();
                        self.batch.files.extend(files);
                    }
                    Err(e) => {
                        self.status = e;
                        return Task::none();
                    }
                }
            }
            Clear => self.batch.files.clear(),
            Remove(i) => {
                if i < self.batch.files.len() {
                    self.batch.files.remove(i);
                }
            }
            Page(i) => self.page = i,
            Layout(i) => {
                self.batch.layout = i;
                self.page = 0;
            }
            Rotate => self.batch.portrait = !self.batch.portrait,
            Paper(i) => self.batch.paper = i,
            Gap(v) => self.batch.gap = v,
            Fill(v) => self.batch.fill = v,
            Mono(v) => self.batch.mono = v,
            Borderless(v) => {
                self.batch.borderless = v;
                return Task::none();
            }
            Exposure(v) => {
                self.batch.tenths = v;
                self.adjust_preview();
                return Task::none();
            }
            Contrast(v) => {
                self.batch.contrast = v;
                self.adjust_preview();
                return Task::none();
            }
            PrintGamma(v) => {
                if let Some(printer) = self.printer().cloned() {
                    self.print_gamma.insert(printer, v);
                }
                return Task::none();
            }
            Copies(v) => {
                self.copies = v;
                return Task::none();
            }
            Rendered(result) => {
                self.rendering = false;
                if self.dirty {
                    return self.preview();
                }
                match result {
                    Ok(sheet) => {
                        self.sheet = Some(sheet);
                        self.adjust_preview();
                    }
                    Err(e) => self.status = e,
                }
                return Task::none();
            }
            Submit => {
                let Some(printer) = self.printer().cloned() else {
                    return Task::none();
                };
                if self.preview.is_none() || self.rendering || self.choosing || self.scanning {
                    return Task::none();
                }
                let batch = self.batch.clone();
                let copies = self.copies;
                let gamma = self.gamma();
                self.submitting = true;
                self.status = "Preparing print job…".into();
                return cosmic::task::future(async move {
                    Message::Print(Done(
                        tokio::task::spawn_blocking(move || {
                            let mut file = tempfile::Builder::new()
                                .suffix(".pdf")
                                .tempfile()
                                .map_err(|e| e.to_string())?;
                            batch
                                .pdf(file.as_file_mut(), gamma)
                                .map_err(|e| e.to_string())?;
                            cups::submit(&printer, file.path(), batch.media(), copies)
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string())),
                    ))
                });
            }
        }
        self.status.clear();
        self.page = self.page.min(self.batch.pages().saturating_sub(1));
        self.sheet = None;
        self.preview = None;
        self.preview()
    }
    // Exposure and contrast changes reuse the current page without decoding the originals.
    fn adjust_preview(&mut self) {
        if let Some(sheet) = &self.sheet {
            let rgba = image::DynamicImage::ImageRgb8(self.batch.adjust(sheet)).into_rgba8();
            self.preview = Some(Handle::from_rgba(
                rgba.width(),
                rgba.height(),
                rgba.into_raw(),
            ));
        }
    }

    // Coalesce slider changes and discard stale pages while a worker is busy.
    fn preview(&mut self) -> Work {
        self.dirty = self.rendering;
        if self.rendering || self.batch.files.is_empty() {
            return Task::none();
        }
        self.rendering = true;
        let batch = self.batch.clone();
        let page = self.page;
        cosmic::task::future(async move {
            Message::Print(Event::Rendered(
                tokio::task::spawn_blocking(move || batch.compose(page, 160).map(Arc::new))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string())),
            ))
        })
    }

    fn setup(&self) -> Element<'_, Event> {
        use Event::*;
        let b = &self.batch;
        let mut col = widget::column::with_capacity(14).spacing(10).push(
            widget::row::with_capacity(2)
                .align_y(cosmic::iced::Alignment::Center)
                .push(widget::text::heading("Printer and photos").width(Length::Fill))
                .push(
                    widget::button::standard("Refresh")
                        .on_press_maybe((!self.scanning).then_some(Refresh)),
                ),
        );
        if self.scanning {
            col = col.push(widget::text("Finding printers…"));
        } else if self.printers.is_empty() {
            col = col.push(widget::text("No printers found. Check CUPS and refresh."));
        } else {
            col = col.push(widget::dropdown(&self.printers, self.selected, Select));
        }
        col = col.push(
            widget::row::with_capacity(2)
                .spacing(8)
                .push(
                    widget::button::standard("Add photos…")
                        .on_press_maybe((!self.choosing).then_some(Add)),
                )
                .push(
                    widget::button::standard("Clear all")
                        .on_press_maybe((!b.files.is_empty()).then_some(Clear)),
                ),
        );
        let pages = b.pages();
        if pages > 0 {
            let mut nav = widget::row::with_capacity(5)
                .spacing(8)
                .align_y(cosmic::iced::Alignment::Center)
                .push(widget::button::standard("Rotate sheet").on_press(Rotate))
                .push(widget::space().width(Length::Fill));
            if pages > 1 {
                nav = nav
                    .push(
                        widget::button::standard("‹")
                            .on_press_maybe((self.page > 0).then(|| Page(self.page - 1))),
                    )
                    .push(widget::text(format!("{} / {}", self.page + 1, pages)))
                    .push(
                        widget::button::standard("›")
                            .on_press_maybe((self.page + 1 < pages).then_some(Page(self.page + 1))),
                    );
            }
            col = col.push(nav);
        }
        if b.files.is_empty() {
            col = col.push(widget::text::caption("Choose JPEG or PNG files."));
        } else {
            let start = self.page * b.per_page();
            let mut files = widget::column::with_capacity(b.per_page()).spacing(4);
            for (i, path) in b.files.iter().enumerate().skip(start).take(b.per_page()) {
                files = files.push(
                    widget::row::with_capacity(2)
                        .spacing(8)
                        .align_y(cosmic::iced::Alignment::Center)
                        .push(
                            widget::text::caption(
                                path.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            )
                            .width(Length::Fill),
                        )
                        .push(widget::button::standard("Remove").on_press(Remove(i))),
                );
            }
            col = col.push(
                widget::container(widget::scrollable(files).height(Length::Shrink)).max_height(76),
            );
        }
        let (cols, rows) = b.grid();
        let orientation = if b.portrait { "Portrait" } else { "Landscape" };
        let layout = if b.per_page() == 1 {
            format!("Sheet layout · {orientation}")
        } else {
            format!("Sheet layout · {orientation} · {cols} × {rows}")
        };
        let margin = if b.per_page() == 1 {
            "Outer sheet margins"
        } else {
            "Sheet margins and gaps between photos"
        };
        col.push(widget::text::heading("Paper size"))
            .push(widget::dropdown(&PAPERS, Some(b.paper), Paper))
            .push(widget::text::heading(layout))
            .push(widget::dropdown(&LAYOUTS, Some(b.layout), Layout))
            .push(
                widget::row::with_capacity(2)
                    .spacing(16)
                    .push(
                        widget::checkbox(b.borderless)
                            .label("Borderless")
                            .on_toggle(Borderless),
                    )
                    .push(
                        widget::checkbox(b.fill)
                            .label("Crop to fill")
                            .on_toggle(Fill),
                    ),
            )
            .push(widget::text(format!("{margin} · {} mm", b.gap)))
            .push(widget::slider(0..=8, b.gap, Gap))
            .into()
    }

    fn preview_panel(&self) -> Element<'_, Event> {
        let pages = self.batch.pages();
        if let Some(handle) = &self.preview {
            widget::image(handle.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .content_fit(cosmic::iced::ContentFit::Contain)
                .into()
        } else {
            widget::container(widget::text(if self.rendering {
                "Rendering preview…"
            } else if pages == 0 {
                "Add photos to preview your print"
            } else {
                "Preview unavailable"
            }))
            .center(Length::Fill)
            .into()
        }
    }

    fn adjustments(&self) -> Element<'_, Event> {
        use Event::*;
        let b = &self.batch;
        widget::column::with_capacity(6)
            .spacing(10)
            .push(widget::text::heading("Photo adjustments"))
            .push(
                widget::checkbox(b.mono)
                    .label("Black and white")
                    .on_toggle(Mono),
            )
            .push(
                widget::row::with_capacity(2)
                    .align_y(cosmic::iced::Alignment::Center)
                    .push(
                        widget::text(format!("Exposure · {:+.1} EV", b.tenths as f32 / 10.))
                            .width(Length::Fill),
                    )
                    .push(widget::button::standard("Reset").on_press(Exposure(0))),
            )
            .push(widget::slider(-30..=30, b.tenths, Exposure))
            .push(
                widget::row::with_capacity(2)
                    .align_y(cosmic::iced::Alignment::Center)
                    .push(widget::text(format!("Contrast · {:+}%", b.contrast)).width(Length::Fill))
                    .push(widget::button::standard("Reset").on_press(Contrast(0))),
            )
            .push(widget::slider(-100..=100, b.contrast, Contrast))
            .into()
    }

    fn actions(&self) -> Element<'_, Event> {
        use Event::*;
        let sheets = self.batch.pages() * self.copies as usize;
        let ready = self.printer().is_some()
            && self.preview.is_some()
            && !self.scanning
            && !self.choosing
            && !self.rendering
            && !self.submitting;
        let mut col = widget::column::with_capacity(7)
            .spacing(8)
            .push(widget::text::heading("Print"))
            .push(
                widget::row::with_capacity(4)
                    .spacing(10)
                    .align_y(cosmic::iced::Alignment::Center)
                    .push(widget::text("Copies").width(Length::Fill))
                    .push(
                        widget::button::standard("−")
                            .on_press_maybe((self.copies > 1).then(|| Copies(self.copies - 1))),
                    )
                    .push(widget::text(self.copies.to_string()))
                    .push(
                        widget::button::standard("+")
                            .on_press_maybe((self.copies < 20).then_some(Copies(self.copies + 1))),
                    ),
            );
        if self.printer().is_some() {
            let gamma = self.gamma();
            col = col
                .push(
                    widget::row::with_capacity(2)
                        .align_y(cosmic::iced::Alignment::Center)
                        .push(
                            widget::text(format!("Print gamma · {:.2}", gamma as f32 / 100.))
                                .width(Length::Fill),
                        )
                        .push(widget::button::standard("Neutral").on_press(PrintGamma(100))),
                )
                .push(widget::slider(100..=200, gamma, PrintGamma))
                .push(widget::text::caption(format!(
                    "Auto contrast · +{}% · Print only",
                    render::print_contrast(gamma)
                )));
        }
        if !self.status.is_empty() {
            col = col.push(widget::text(&self.status));
        }
        let label = if sheets == 1 {
            "Print 1 sheet".into()
        } else {
            format!("Print {sheets} sheets")
        };
        col.push(
            widget::button::suggested(label)
                .width(Length::Fill)
                .on_press_maybe(ready.then_some(Submit)),
        )
        .into()
    }

    pub fn view(&self, width: f32, height: f32) -> Element<'_, Event> {
        let compact = width < 760.;
        let left = if compact {
            Length::Fill
        } else {
            Length::Fixed(356.)
        };
        let bottom = 250.;
        let top = if compact {
            330.
        } else {
            (height - bottom - 22.).clamp(400., 800.)
        };
        let card = |content| {
            widget::container(content)
                .padding(16)
                .class(cosmic::theme::Container::Card)
        };
        let setup = self.setup();
        let preview = card(self.preview_panel()).width(Length::Fill).height(top);
        let adjustments = card(self.adjustments()).width(left);
        let actions = self.actions();
        if compact {
            widget::column::with_capacity(4)
                .spacing(12)
                .push(card(setup).width(left))
                .push(preview)
                .push(adjustments)
                .push(card(actions).width(Length::Fill))
                .into()
        } else {
            widget::column::with_capacity(2)
                .spacing(12)
                .push(
                    widget::row::with_capacity(2)
                        .spacing(12)
                        .push(
                            card(widget::scrollable(setup).into())
                                .width(left)
                                .height(top),
                        )
                        .push(preview),
                )
                .push(
                    widget::row::with_capacity(2)
                        .spacing(12)
                        .push(adjustments.height(bottom))
                        .push(
                            card(widget::scrollable(actions).into())
                                .height(bottom)
                                .width(Length::Fill),
                        ),
                )
                .into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn print_gamma_is_specific_to_the_queue() {
        let mut print = Print::new();
        let _ = print.update(Event::Queues(vec![
            "Canon_SELPHY_CP1500".into(),
            "Office".into(),
        ]));
        assert_eq!(print.gamma(), 150);
        let _ = print.update(Event::PrintGamma(140));
        let _ = print.update(Event::Select(1));
        assert_eq!(print.gamma(), 100);
        let _ = print.update(Event::Select(0));
        assert_eq!(print.gamma(), 140);
        let _ = print.update(Event::PrintGamma(100));
        assert_eq!(print.gamma(), 100);
    }
}
