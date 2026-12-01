use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    thread,
};

use futures::channel::oneshot;
use gpui::{
    div, rgb, px, Context, FontWeight, MouseButton, MouseUpEvent, PathPromptOptions, Render,
    Window,
};
use gpui::prelude::*;

use crate::backend;

#[derive(Clone, Copy)]
enum ArchiveAction {
    Inspect,
    Test,
    Extract,
}

pub struct RipApp {
    busy: bool,
    status: String,
    command: String,
    output: String,
}

impl Default for RipApp {
    fn default() -> Self {
        Self {
            busy: false,
            status: "Ready".to_owned(),
            command: "No operation has been run yet.".to_owned(),
            output: "Choose an action to get started. The Rust interface delegates archive work to the existing C++ RIP backend.".to_owned(),
        }
    }
}

impl RipApp {
    fn set_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.busy = false;
        self.status = "Something went wrong".to_owned();
        self.output = message;
        cx.notify();
    }

    fn set_ready(&mut self, cx: &mut Context<Self>) {
        self.busy = false;
        self.status = "Ready".to_owned();
        cx.notify();
    }

    fn on_create(
        &mut self,
        _: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }

        self.status = "Choose a file or folder to archive…".to_owned();
        cx.notify();

        let source_dialog = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Choose the file or folder to add to the archive".into()),
        });

        cx.spawn(async move |this, cx| {
            let source = match source_dialog.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => path,
                    None => {
                        let _ = this.update(cx, |view, cx| view.set_ready(cx));
                        return;
                    }
                },
                Ok(Ok(None)) => {
                    let _ = this.update(cx, |view, cx| view.set_ready(cx));
                    return;
                }
                Ok(Err(error)) => {
                    let message = format!("The file picker could not be opened: {error}");
                    let _ = this.update(cx, |view, cx| view.set_error(message, cx));
                    return;
                }
                Err(_) => {
                    let _ = this.update(cx, |view, cx| view.set_ready(cx));
                    return;
                }
            };

            let initial_directory = source
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf();

            let suggested_name = format!(
                "{}.rip",
                source
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("archive")
            );

            let save_dialog = match this.update(cx, |_, cx| {
                cx.prompt_for_new_path(&initial_directory, Some(&suggested_name))
            }) {
                Ok(receiver) => receiver,
                Err(error) => {
                    let message = format!("Could not open the save dialog: {error}");
                    let _ = this.update(cx, |view, cx| view.set_error(message, cx));
                    return;
                }
            };

            let mut destination = match save_dialog.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) | Err(_) => {
                    let _ = this.update(cx, |view, cx| view.set_ready(cx));
                    return;
                }
                Ok(Err(error)) => {
                    let message = format!("The save dialog failed: {error}");
                    let _ = this.update(cx, |view, cx| view.set_error(message, cx));
                    return;
                }
            };

            let has_rip_extension = destination
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("rip"));

            if !has_rip_extension {
                destination.set_extension("rip");
            }

            let arguments = vec![
                OsString::from("create"),
                destination.into_os_string(),
                source.into_os_string(),
            ];

            let _ = this.update(cx, |view, cx| {
                view.start_backend("Creating archive".to_owned(), arguments, cx)
            });
        })
        .detach();
    }

    fn on_open(
        &mut self,
        _: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_archive(ArchiveAction::Inspect, cx);
    }

    fn on_test(
        &mut self,
        _: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_archive(ArchiveAction::Test, cx);
    }

    fn on_extract(
        &mut self,
        _: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_archive(ArchiveAction::Extract, cx);
    }

    fn choose_archive(&mut self, action: ArchiveAction, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }

        self.status = match action {
            ArchiveAction::Inspect => "Choose a RIP archive to open…",
            ArchiveAction::Test => "Choose a RIP archive to verify…",
            ArchiveAction::Extract => "Choose a RIP archive to extract…",
        }
        .to_owned();
        cx.notify();

        let archive_dialog = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select a .rip archive".into()),
        });

        cx.spawn(async move |this, cx| {
            let archive = match archive_dialog.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => path,
                    None => {
                        let _ = this.update(cx, |view, cx| view.set_ready(cx));
                        return;
                    }
                },
                Ok(Ok(None)) | Err(_) => {
                    let _ = this.update(cx, |view, cx| view.set_ready(cx));
                    return;
                }
                Ok(Err(error)) => {
                    let message = format!("The archive picker could not be opened: {error}");
                    let _ = this.update(cx, |view, cx| view.set_error(message, cx));
                    return;
                }
            };

            let (label, arguments) = match action {
                ArchiveAction::Inspect => (
                    "Opening archive",
                    vec![OsString::from("list"), archive.into_os_string()],
                ),
                ArchiveAction::Test => (
                    "Testing archive",
                    vec![OsString::from("test"), archive.into_os_string()],
                ),
                ArchiveAction::Extract => {
                    let output_dialog = match this.update(cx, |_, cx| {
                        cx.prompt_for_paths(PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: Some("Choose where the archive should be extracted".into()),
                        })
                    }) {
                        Ok(receiver) => receiver,
                        Err(error) => {
                            let message =
                                format!("Could not open the destination folder picker: {error}");
                            let _ = this.update(cx, |view, cx| view.set_error(message, cx));
                            return;
                        }
                    };

                    let destination = match output_dialog.await {
                        Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                            Some(path) => path,
                            None => {
                                let _ = this.update(cx, |view, cx| view.set_ready(cx));
                                return;
                            }
                        },
                        Ok(Ok(None)) | Err(_) => {
                            let _ = this.update(cx, |view, cx| view.set_ready(cx));
                            return;
                        }
                        Ok(Err(error)) => {
                            let message =
                                format!("The destination folder picker failed: {error}");
                            let _ = this.update(cx, |view, cx| view.set_error(message, cx));
                            return;
                        }
                    };

                    (
                        "Extracting archive",
                        vec![
                            OsString::from("extract"),
                            archive.into_os_string(),
                            destination.into_os_string(),
                        ],
                    )
                }
            };

            let _ = this.update(cx, |view, cx| {
                view.start_backend(label.to_owned(), arguments, cx)
            });
        })
        .detach();
    }

    fn start_backend(
        &mut self,
        label: String,
        arguments: Vec<OsString>,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }

        let preview = arguments
            .iter()
            .map(|argument| argument.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");

        self.busy = true;
        self.status = format!("{label}…");
        self.command = format!("rip {preview}");
        self.output = "The C++ backend is running in a worker thread. The window remains responsive.".to_owned();
        cx.notify();

        let (sender, receiver) = oneshot::channel::<Result<String, String>>();

        let spawn_result = thread::Builder::new()
            .name("rip-cpp-backend".to_owned())
            .spawn(move || {
                let result = backend::execute(&arguments);
                let _ = sender.send(result);
            });

        if let Err(error) = spawn_result {
            self.set_error(
                format!("Could not start the backend worker thread: {error}"),
                cx,
            );
            return;
        }

        cx.spawn(async move |this, cx| {
            let result = receiver
                .await
                .unwrap_or_else(|_| Err("The backend worker stopped unexpectedly.".to_owned()));

            let _ = this.update(cx, |view, cx| {
                view.busy = false;

                match result {
                    Ok(output) => {
                        view.status = "Completed".to_owned();
                        view.output = output;
                    }
                    Err(error) => {
                        view.status = "Failed".to_owned();
                        view.output = error;
                    }
                }

                // Avoid building an enormous text element for archives with
                // very large directory listings.
                if view.output.chars().count() > 16_000 {
                    view.output = view.output.chars().take(16_000).collect::<String>()
                        + "\n\n[Output truncated]";
                }

                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for RipApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("rip-v2-root")
            .size_full()
            .flex()
            .flex_row()
            .bg(rgb(0x0C0F15))
            .text_color(rgb(0xE8EAF0))
            .child(
                div()
                    .w(px(242.0))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .p(px(22.0))
                    .bg(rgb(0x111620))
                    .border_r_1()
                    .border_color(rgb(0x242B39))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .size(px(42.0))
                                    .rounded_lg()
                                    .bg(rgb(0x8B5CF6))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(18.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xFFFFFF))
                                    .child("R"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(19.0))
                                            .font_weight(FontWeight::BOLD)
                                            .child("RIP"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0x8993A7))
                                            .child("ARCHIVE TOOLKIT"),
                                    ),
                            ),
                    )
                    .child(div().h(px(1.0)).w_full().bg(rgb(0x242B39)))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0x78849A))
                            .child("WORKSPACE"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(7.0))
                            .child(
                                div()
                                    .w_full()
                                    .rounded_md()
                                    .bg(rgb(0x28233A))
                                    .text_color(rgb(0xD8C9FF))
                                    .px(px(12.0))
                                    .py(px(11.0))
                                    .cursor_pointer()
                                    .on_mouse_up(MouseButton::Left, cx.listener(Self::on_create))
                                    .child("＋  Create archive"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .rounded_md()
                                    .px(px(12.0))
                                    .py(px(11.0))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(0x1B2230)))
                                    .on_mouse_up(MouseButton::Left, cx.listener(Self::on_open))
                                    .child("▤  Open archive"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .rounded_md()
                                    .px(px(12.0))
                                    .py(px(11.0))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(0x1B2230)))
                                    .on_mouse_up(MouseButton::Left, cx.listener(Self::on_test))
                                    .child("✓  Test archive"),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .rounded_md()
                                    .px(px(12.0))
                                    .py(px(11.0))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(0x1B2230)))
                                    .on_mouse_up(MouseButton::Left, cx.listener(Self::on_extract))
                                    .child("↧  Extract archive"),
                            ),
                    )
                    .flex_1()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(div().text_xs().text_color(rgb(0x78849A)).child("VERSION"))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(0xAAB2C1))
                                    .child("2.0.0 · Rust + C++"),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .p(px(30.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_xl()
                                            .font_weight(FontWeight::BOLD)
                                            .child("Archive workspace"),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(rgb(0x8993A7))
                                            .child("Create, inspect, verify and extract RIP archives."),
                                    ),
                            )
                            .child(
                                div()
                                    .rounded_md()
                                    .bg(if self.busy {
                                        rgb(0x3A2E1C)
                                    } else {
                                        rgb(0x17352B)
                                    })
                                    .text_color(if self.busy {
                                        rgb(0xF5C978)
                                    } else {
                                        rgb(0x83D8B1)
                                    })
                                    .px(px(13.0))
                                    .py(px(8.0))
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .child(if self.busy { "WORKING" } else { "READY" }),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(0x34304A))
                            .bg(rgb(0x191725))
                            .p(px(26.0))
                            .flex()
                            .flex_col()
                            .gap(px(11.0))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xB9A3FF))
                                    .child("RIP ARCHIVE TOOLKIT · VERSION 2"),
                            )
                            .child(
                                div()
                                    .text_size(px(27.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child("Your files. One archive."),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(0xA6A1B7))
                                    .child("A new native interface, powered by the proven C++ archive and compression engine."),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xAAB2C1))
                                    .child("QUICK ACTIONS"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(rgb(0x34304A))
                                            .bg(rgb(0x171923))
                                            .p(px(17.0))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(0x211E2E)))
                                            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_create))
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.0))
                                            .child(div().text_size(px(21.0)).text_color(rgb(0xB9A3FF)).child("＋"))
                                            .child(div().font_weight(FontWeight::BOLD).child("Create"))
                                            .child(div().text_xs().text_color(rgb(0x8993A7)).child("Pack a file or folder into .rip")),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(rgb(0x29384B))
                                            .bg(rgb(0x151C27))
                                            .p(px(17.0))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(0x1C2938)))
                                            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_open))
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.0))
                                            .child(div().text_size(px(21.0)).text_color(rgb(0x8CC8FF)).child("▤"))
                                            .child(div().font_weight(FontWeight::BOLD).child("Open"))
                                            .child(div().text_xs().text_color(rgb(0x8993A7)).child("Browse the archive contents")),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(rgb(0x2A3A34))
                                            .bg(rgb(0x151F1C))
                                            .p(px(17.0))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(0x1C2C26)))
                                            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_test))
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.0))
                                            .child(div().text_size(px(21.0)).text_color(rgb(0x83D8B1)).child("✓"))
                                            .child(div().font_weight(FontWeight::BOLD).child("Verify"))
                                            .child(div().text_xs().text_color(rgb(0x8993A7)).child("Check archive integrity")),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(rgb(0x3B3540))
                                            .bg(rgb(0x1D1920))
                                            .p(px(17.0))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(0x2B2029)))
                                            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_extract))
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.0))
                                            .child(div().text_size(px(21.0)).text_color(rgb(0xE5A6C5)).child("↧"))
                                            .child(div().font_weight(FontWeight::BOLD).child("Extract"))
                                            .child(div().text_xs().text_color(rgb(0x8993A7)).child("Unpack an existing archive")),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(180.0))
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(0x242B39))
                            .bg(rgb(0x111620))
                            .p(px(18.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::BOLD)
                                            .child("Activity"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(if self.busy {
                                                rgb(0xF5C978)
                                            } else {
                                                rgb(0x83D8B1)
                                            })
                                            .child(self.status.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x8993A7))
                                    .child(self.command.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .overflow_y_scroll()
                                    .rounded_md()
                                    .bg(rgb(0x0B0E14))
                                    .p(px(14.0))
                                    .text_sm()
                                    .text_color(rgb(0xB5BECE))
                                    .child(self.output.clone()),
                            ),
                    ),
            )
    }
}
