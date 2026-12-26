// Adapted from SolidCraft (MIT OR Apache-2.0), apps/solidcraft-web/src/main.rs at dd80203d8e, reduced;
// see ATTRIBUTION.md.

//! ResinSupport in the browser: starts the egui front end on the page's canvas, with WebGPU where
//! the browser has it and WebGL2 otherwise (`?webgl` asks for it), and asks before the tab closes on
//! unsaved work. Built with Trunk (`Trunk.toml`).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

#[cfg(target_arch = "wasm32")]
mod page {
    use std::cell::Cell;

    use eframe::egui_wgpu::WgpuSetup;
    use eframe::wgpu::Backends;
    use resin_ui_egui::ResinApp;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use web_sys::{BeforeUnloadEvent, HtmlCanvasElement, Window};

    thread_local! {
        /// The scene has changes not saved.
        static UNSAVED: Cell<bool> = const { Cell::new(false) };
    }

    struct Page(ResinApp);

    impl eframe::App for Page {
        fn ui(&mut self, ui: &mut eframe::egui::Ui, frame: &mut eframe::Frame) {
            self.0.ui(ui, frame);
            UNSAVED.set(self.0.session.modified());
        }

        fn save(&mut self, storage: &mut dyn eframe::Storage) {
            self.0.save(storage);
        }
    }

    fn ask_before_unload(window: &Window) {
        let ask = Closure::<dyn FnMut(BeforeUnloadEvent)>::new(|e: BeforeUnloadEvent| {
            if UNSAVED.get() {
                e.prevent_default();
                // Older browsers ask only for a value.
                e.set_return_value("unsaved");
            }
        });
        let _ = window.add_event_listener_with_callback("beforeunload", ask.as_ref().unchecked_ref());
        // The listener lives as long as the page.
        ask.forget();
    }

    async fn start(window: &Window) -> Result<(), String> {
        let document = window.document().ok_or("the page has no document")?;
        let canvas = document.get_element_by_id("app").and_then(|e| e.dyn_into::<HtmlCanvasElement>().ok()).ok_or("the page has no canvas")?;
        let mut options = eframe::WebOptions::default();
        let webgl = window.location().search().is_ok_and(|q| q.trim_start_matches('?').split('&').any(|flag| flag == "webgl"));
        if webgl && let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
            setup.instance_descriptor.backends = Backends::GL;
        }
        eframe::WebRunner::new()
            .start(
                canvas,
                options,
                Box::new(|cc| {
                    let mut app = ResinApp::new(cc)?;
                    app.keep_unsaved_work(&cc.egui_ctx);
                    Ok(Box::new(Page(app)) as Box<dyn eframe::App>)
                }),
            )
            .await
            .map_err(|e| format!("{e:?}"))
    }

    pub fn main() {
        eframe::WebLogger::init(log::LevelFilter::Warn).ok();
        // This same program is the page's worker (`worker.js`): there it slices, and shows nothing.
        if resin_ui_egui::web_worker::serve() {
            return;
        }
        wasm_bindgen_futures::spawn_local(async {
            let Some(window) = web_sys::window() else { return };
            ask_before_unload(&window);
            let started = start(&window).await;
            let Some(loading) = window.document().and_then(|d| d.get_element_by_id("loading")) else { return };
            match started {
                Ok(()) => loading.remove(),
                Err(e) => {
                    log::error!("{e}");
                    loading.set_text_content(Some(&format!("ResinSupport could not start: {e}. It needs a browser with WebGPU or WebGL2.")));
                }
            }
        });
    }
}

fn main() {
    #[cfg(target_arch = "wasm32")]
    page::main();
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("resinsupport-web runs in a browser: build it with `trunk build` from apps/resinsupport-web");
}
