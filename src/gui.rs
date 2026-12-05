//! Overlay penceresi. Faz 0'da yalnizca acilip kapanan bos bir pencere:
//! amac arayuz degil, Windows'ta artifact dongusunun calistigini kanitlamak.

use std::time::Instant;

/// Pencere baslik cubugunda gosterilen, olculen acilis suresi.
pub struct Acilis {
    pub basladi: Instant,
    pub ilk_kare_ms: Option<f64>,
}

impl Acilis {
    pub fn yeni() -> Self {
        Self {
            basladi: Instant::now(),
            ilk_kare_ms: None,
        }
    }
}

impl eframe::App for Acilis {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        // Ilk kare cizildigi anda gecen sureyi kaydet. Faz 5'te bu sayi
        // "soguk acilis < 500 ms" hedefinin olcumu olacak.
        let ms = self.basladi.elapsed().as_secs_f64() * 1000.0;
        if self.ilk_kare_ms.is_none() {
            self.ilk_kare_ms = Some(ms);
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                ui.heading("poe2-pricecheck");
                ui.label(format!("v{}", env!("CARGO_PKG_VERSION")));
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(12.0);
                ui.label("Faz 0: artifact dongusu kaniti");
                ui.add_space(8.0);
                if let Some(ms) = self.ilk_kare_ms {
                    ui.label(format!("ilk kare: {ms:.1} ms (warm-up, olcum degil)"));
                }
                ui.add_space(16.0);
                if ui.button("Kapat").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                ui.add_space(8.0);
                ui.weak("ESC ile de kapanir");
            });
        });

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// Pencereyi acar ve kapanana kadar bloklar.
pub fn calistir() -> eframe::Result<()> {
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
        Box::new(|_cc| Ok(Box::new(Acilis::yeni()))),
    )
}
