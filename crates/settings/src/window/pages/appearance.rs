use vino_ui::eframe::egui;
use vino_ui::theme::ThemeMode;

use crate::window::SettingsWindow;

impl SettingsWindow {
    pub(in crate::window) fn appearance(&mut self, ui: &mut egui::Ui) {
        if self.config_broken_banner(ui) {
            return;
        }
        let mut mode = ThemeMode::parse(self.config.theme());
        let mut title_bar = self.config.system_title_bar();
        let mut colors = self.config.system_colors();
        if vino_ui::window::appearance_group(
            ui,
            &mut mode,
            &mut title_bar,
            &mut self.app_title_bar,
            &mut colors,
        ) {
            self.config.theme = (mode != ThemeMode::System).then(|| mode.as_str().to_owned());
            self.config.system_title_bar = title_bar.then_some(true);
            self.config.system_colors = colors.then_some(true);
            self.save_config();
        }
    }
}
