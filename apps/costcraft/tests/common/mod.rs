//! Drives the whole window without one: by the names a screen reader would say.
#![allow(dead_code)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use costcraft_app::{App, Dialogs, busy};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

pub struct Window {
    pub harness: Harness<'static, Option<App>>,
    pub folder: tempfile::TempDir,
}

/// A window whose file dialogs answer with these paths, relative to its own folder.
pub fn window(size: [f32; 2], theme: egui::Theme, answers: &[&str]) -> Window {
    let folder = tempfile::tempdir().unwrap();
    window_in(folder, size, theme, answers)
}

pub fn window_in(
    folder: tempfile::TempDir,
    size: [f32; 2],
    theme: egui::Theme,
    answers: &[&str],
) -> Window {
    let answers: Vec<PathBuf> = answers.iter().map(|a| folder.path().join(a)).collect();
    let data = folder.path().join("data");
    let name = match theme {
        egui::Theme::Dark => "dark",
        egui::Theme::Light => "light",
    };
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("preferences.txt"), format!("theme={name}\n")).unwrap();
    let harness = Harness::builder()
        .with_size(size)
        .with_max_steps(64)
        .build_ui_state(
            move |ui, app: &mut Option<App>| {
                app.get_or_insert_with(|| {
                    App::new(ui.ctx(), &data, Dialogs::Scripted(answers.clone()), None)
                })
                .frame(ui);
            },
            None,
        );
    let mut window = Window { harness, folder };
    window.settle();
    window
}

impl Window {
    pub fn app(&self) -> &App {
        self.harness.state().as_ref().unwrap()
    }

    /// Runs until no work is left in the background.
    pub fn settle(&mut self) {
        let start = Instant::now();
        for _ in 0..4 {
            self.harness.run_steps(3);
            while busy(&self.harness.ctx) {
                assert!(start.elapsed() < Duration::from_secs(60), "still busy");
                std::thread::sleep(Duration::from_millis(4));
                self.harness.run_steps(1);
            }
        }
    }

    pub fn click(&mut self, name: &str) {
        self.harness.get_by_label(name).click_accesskit();
        self.settle();
    }

    /// Opens a page from the rail.
    pub fn page(&mut self, name: &str) {
        self.harness
            .get_by_role_and_label(egui::accesskit::Role::Tab, name)
            .click_accesskit();
        self.settle();
        assert_eq!(self.app().page.name(), name);
    }

    pub fn press(&mut self, modifiers: egui::Modifiers, key: egui::Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.settle();
    }

    /// The user closes the window.
    pub fn close(&mut self) {
        let input = self.harness.input_mut();
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.events.push(egui::ViewportEvent::Close);
        self.harness.step();
        let input = self.harness.input_mut();
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.events.clear();
        self.settle();
    }

    pub fn copy_now(&mut self) {
        let ctx = self.harness.ctx.clone();
        self.harness.state_mut().as_mut().unwrap().copy_now(&ctx);
        self.settle();
    }

    pub fn model(&self) -> costcraft_core::Model {
        let session = self.app().session.as_ref().unwrap();
        (*session.doc.state().model).clone()
    }

    pub fn has(&self, name: &str) -> bool {
        self.harness.query_all_by_label_contains(name).count() > 0
    }

    /// Replaces the text of a field and leaves it.
    pub fn fill(&mut self, name: &str, text: &str) {
        let role = egui::accesskit::Role::TextInput;
        self.harness.get_by_role_and_label(role, name).focus();
        self.harness.run_steps(1);
        self.harness
            .key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        self.harness.run_steps(1);
        self.harness
            .get_by_role_and_label(role, name)
            .type_text(text);
        self.harness.run_steps(1);
        self.harness.key_press(egui::Key::Enter);
        self.settle();
    }

    pub fn sample() -> Self {
        Self::sample_at([1440.0, 900.0], egui::Theme::Light, &[])
    }

    pub fn sample_at(size: [f32; 2], theme: egui::Theme, answers: &[&str]) -> Self {
        let mut window = window(size, theme, answers);
        window.click("Explore the sample");
        window
    }

    /// Writes a picture when `COSTCRAFT_SHOTS` names a folder.
    pub fn shot(&mut self, name: &str) {
        let Some(folder) = std::env::var_os("COSTCRAFT_SHOTS") else {
            return;
        };
        let image = self.harness.render().expect("a picture");
        let path = PathBuf::from(folder).join(format!("{name}.png"));
        image.save(path).expect("written");
    }
}
