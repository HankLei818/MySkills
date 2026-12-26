use super::*;
#[path = "compare.rs"]
mod comparison;
impl App {
    pub(super) fn matrix(&mut self, ui: &mut Ui) {
        self.install_matrix(ui);
    }
}
