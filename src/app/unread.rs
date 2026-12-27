//! A file of the profile that is there and cannot be read (a damaged disk, a
//! refusal): the store leaves it alone (see `store::Store::unreadable`), and
//! this bar says so — an empty list of favourites, without a word, looks
//! like favourites that are lost.

use super::*;
use crate::icons::{self, Icon};
use eframe::egui::{Align, Layout, RichText, Sense};

/// What a file of the profile holds, in the person's words.
fn what(file: &str) -> &'static str {
    match file {
        "settings.txt" => tr("vos réglages"),
        "bookmarks.tsv" => tr("vos favoris"),
        "reading.tsv" => tr("votre liste de lecture"),
        "logins.tsv" => tr("la liste de vos comptes"),
        "extensions.txt" => tr("la liste de vos extensions"),
        "downloads.tsv" => tr("la liste de vos téléchargements"),
        "containers.tsv" => tr("vos conteneurs"),
        "buttons.tsv" => tr("vos boutons"),
        _ => tr("vos choix pour certains sites"),
    }
}

impl Sanaga {
    pub(super) fn unread_bar_visible(&self) -> bool {
        !self.unread_dismissed && !self.store.unreadable().is_empty()
    }

    pub(super) fn unread_bar(&mut self, ui: &mut Ui, th: &Theme) {
        let mut names: Vec<&str> = self.store.unreadable().iter().map(|f| what(f)).collect();
        names.dedup();
        let text = tf("Sanaga n’a pas pu lire {}. Rien n’est effacé, mais ce que vous y changez maintenant ne sera pas gardé.", &[&names.join(", ")]);
        ui.horizontal_centered(|ui| {
            ui.add_space(14.0);
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::Info, th.accent);
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                if super::chrome::icon_button_small(ui, Icon::Close, th).tip(tr("Fermer")).clicked() {
                    self.unread_dismissed = true;
                }
                if ui.button(tr("Ouvrir le dossier")).clicked() {
                    if let Some(dir) = self.store.data_dir() {
                        crate::desktop::open_folder(dir);
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(text).size(13.0).color(th.text)).truncate());
                });
            });
        });
    }
}
