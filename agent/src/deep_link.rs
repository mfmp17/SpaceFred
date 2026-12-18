//! Deep-link navigation (`spaceman://`) into Settings panes, features, and Labs.

#[cfg(target_os = "macos")]
use rune::Tx;

#[cfg(target_os = "macos")]
use crate::host;
use crate::{Pane, Ui, onboarding};

impl Ui {
    /// Opens Settings onto a validated `spaceman://` deep-link target.
    ///
    /// Security invariant: only changes UI pane selection and highlight state;
    /// never mutates `self.doc` or enables any setting/Lab.
    pub fn open_target(&mut self, target: spaceman::deep_link::OpenTarget) {
        onboarding::dismiss(self);
        self.hud_preview = None;
        self.overlay_preview = None;
        self.switcher_preview = None;
        let pane = match target.pane {
            Some(deep_pane) => {
                let pane = Pane::from_deep_link(deep_pane);
                if pane.visible(self.doc.labs()) {
                    pane
                } else {
                    let line = format!(
                        "spaceman: deep link pane '{}' is behind an off [labs] switch; opening General\n",
                        pane.key()
                    );
                    drop(std::io::Write::write_all(
                        &mut std::io::stderr().lock(),
                        line.as_bytes(),
                    ));
                    Pane::General
                }
            }
            None => {
                if let Some(note) = &target.diagnostic {
                    let line = format!("spaceman: deep link: {note}\n");
                    drop(std::io::Write::write_all(
                        &mut std::io::stderr().lock(),
                        line.as_bytes(),
                    ));
                }
                Pane::General
            }
        };
        self.select_pane(pane);
        self.highlight_lab = target.highlight_lab;
        self.highlight_feature = target.highlight_feature;
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn on_open_url(ui: &mut Ui, link: &str, tx: &mut Tx) {
    match spaceman::deep_link::parse_url(link) {
        Ok(parsed) => {
            tx.instant();
            ui.open_target(parsed.resolve());
            if let Some(window) = &ui.window {
                host::bring_window_forward(window);
            }
        }
        Err(error) => {
            let line = format!("spaceman: ignored deep link ({error})\n");
            drop(std::io::Write::write_all(
                &mut std::io::stderr().lock(),
                line.as_bytes(),
            ));
        }
    }
}
