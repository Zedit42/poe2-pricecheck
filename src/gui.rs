//! Overlay window. In Phase 0 this is just an empty window that opens and
//! closes: the goal is not the interface but proving that the artifact loop
//! runs on Windows.

use std::time::Instant;

/// Startup timing shown in the window title area.
pub struct Startup {
    pub started: Instant,
    pub first_frame_ms: Option<f64>,
}

impl Startup {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            first_frame_ms: None,
        }
    }
}

impl eframe::App for Startup {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Record the elapsed time when the first frame is drawn. In Phase 5
        // this number becomes the measurement for the "cold start < 500 ms"
        // target.
        let ms = self.started.elapsed().as_secs_f64() * 1000.0;
        if self.first_frame_ms.is_none() {
            self.first_frame_ms = Some(ms);
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                ui.heading("poe2-pricecheck");
                ui.label(format!("v{}", env!("CARGO_PKG_VERSION")));
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(12.0);
                ui.label("Phase 0: artifact loop proof");
                ui.add_space(8.0);
                if let Some(ms) = self.first_frame_ms {
                    ui.label(format!(
                        "first frame: {ms:.1} ms (warm-up, not a measurement)"
                    ));
                }
                ui.add_space(16.0);
                if ui.button("Close").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                ui.add_space(8.0);
                ui.weak("ESC also closes the window");
            });
        });

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// Opens the window and blocks until it closes.
pub fn run() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([420.0, 300.0])
            .with_min_inner_size([320.0, 220.0])
            .with_title("poe2-pricecheck"),
        ..Default::default()
    };
    eframe::run_native(
        "poe2-pricecheck",
        opts,
        Box::new(|_cc| Ok(Box::new(Startup::new()))),
    )
}
