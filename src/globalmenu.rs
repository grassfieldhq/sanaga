//! Sanaga's menus in the desktop's own menu bar (Grassfield's, KDE's): File,
//! Edit, View, History, Bookmarks, Tab and Tools, with their shortcuts, ticks
//! and greyed lines. GTK 4 has nothing for this, so Sanaga speaks the two
//! small D-Bus protocols itself: it registers with
//! `com.canonical.AppMenu.Registrar` when one runs, and answers it as
//! `com.canonical.dbusmenu`. On a desktop with no such menu bar nothing is
//! published and nothing runs: Sanaga's own menu (⋮) holds the same actions.
//!
//! The menu acts on the window used last. It is described again only when
//! what it shows changed (another tab, a tick, the language).

use crate::i18n::tr;
use gtk::gio;
use gtk::glib::{self, prelude::*, Variant, VariantDict, VariantTy};
use std::cell::RefCell;

const REGISTRAR: &str = "com.canonical.AppMenu.Registrar";
const REGISTRAR_PATH: &str = "/com/canonical/AppMenu/Registrar";
const PATH: &str = "/site/grassfield/Sanaga/MenuBar";
const INTERFACE: &str = "com.canonical.dbusmenu";

/// What the lines of the menus depend on, for the window in use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// A web page is shown (not one of Sanaga's own).
    pub page: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub closed_tab: bool,
    pub several_tabs: bool,
    pub reader: bool,
    pub sidebar: bool,
    pub bookmarks_bar: bool,
    pub focus_mode: bool,
    pub split: bool,
    pub pinned: bool,
    pub starred: bool,
}

/// One line of a menu.
struct Line {
    label: &'static str,
    /// Its keys, as D-Bus menus name them: "Control+Shift+T" ("" for none).
    keys: &'static str,
    /// The name of what it does (`Sanaga::run_command`); "" for a separator.
    action: &'static str,
    enabled: bool,
    ticked: Option<bool>,
}

fn line(label: &'static str, keys: &'static str, action: &'static str) -> Line {
    Line { label, keys, action, enabled: true, ticked: None }
}

impl Line {
    fn when(self, enabled: bool) -> Line {
        Line { enabled, ..self }
    }
    fn tick(self, on: bool) -> Line {
        Line { ticked: Some(on), ..self }
    }
}

fn separator() -> Line {
    line("", "", "")
}

/// The menus, in the order of the bar. (The desktop adds the application's
/// own menu before them and the Window menu after.)
fn menus(l: &Look) -> Vec<(&'static str, Vec<Line>)> {
    vec![
        (
            tr("Fichier"),
            vec![
                line(tr("Nouvel onglet"), "Control+T", "new"),
                line(tr("Nouvelle fenêtre"), "Control+N", "window"),
                line(tr("Nouvel onglet privé"), "Control+Shift+N", "private"),
                separator(),
                line(tr("Aller à une adresse…"), "Control+L", "addr"),
                separator(),
                line(tr("Fermer l'onglet"), "Control+W", "close"),
                line(tr("Rouvrir l'onglet fermé"), "Control+Shift+T", "reopen").when(l.closed_tab),
                line(tr("Rouvrir la fenêtre fermée"), "", "reopenwindow"),
                separator(),
                line(tr("Enregistrer la page"), "Control+S", "savepage").when(l.page),
                line(tr("Imprimer…"), "Control+P", "print").when(l.page),
            ],
        ),
        (
            tr("Édition"),
            vec![
                line(tr("Annuler la modification"), "Control+Z", "edit:Undo"),
                line(tr("Rétablir la modification"), "Control+Shift+Z", "edit:Redo"),
                separator(),
                line(tr("Couper"), "Control+X", "edit:Cut"),
                line(tr("Copier"), "Control+C", "edit:Copy"),
                line(tr("Coller"), "Control+V", "edit:Paste"),
                line(tr("Tout sélectionner"), "Control+A", "edit:SelectAll"),
                separator(),
                line(tr("Rechercher dans la page"), "Control+F", "find"),
                line(tr("Résultat suivant"), "Control+G", "findnext").when(l.page),
                line(tr("Résultat précédent"), "Control+Shift+G", "findprev").when(l.page),
                separator(),
                line(tr("Remplir avec mes coordonnées"), "Control+Shift+F", "contacts").when(l.page),
            ],
        ),
        (
            tr("Présentation"),
            vec![
                line(tr("Actualiser"), "Control+R", "reload"),
                line(tr("Lecteur"), "Control+Shift+R", "reader").tick(l.reader).when(l.page || l.reader),
                line(tr("Traduire la page"), "", "translate").when(l.page),
                separator(),
                line(tr("Agrandir"), "Control+plus", "zin"),
                line(tr("Réduire"), "Control+minus", "zout"),
                line(tr("Taille réelle"), "Control+0", "zreset"),
                separator(),
                line(tr("Barre latérale"), "Control+Shift+L", "sidebar").tick(l.sidebar),
                line(tr("Barre des favoris"), "Control+Shift+B", "bmbar").tick(l.bookmarks_bar),
                line(tr("Mode focus"), "F9", "focus").tick(l.focus_mode),
                line(tr("Plein écran"), "F11", "fullscreen"),
            ],
        ),
        (
            tr("Historique"),
            vec![
                line(tr("Précédent"), "Alt+Left", "back").when(l.can_back),
                line(tr("Suivant"), "Alt+Right", "fwd").when(l.can_forward),
                line(tr("Page d'accueil"), "Alt+Home", "home"),
                separator(),
                line(tr("Tout l'historique"), "Control+H", "history"),
                line(tr("Téléchargements"), "Control+J", "downloads"),
                separator(),
                line(tr("Effacer les données de navigation…"), "Control+Shift+Delete", "cleardata"),
            ],
        ),
        (
            tr("Favoris"),
            vec![
                line(tr("Ajouter cette page aux favoris"), "Control+D", "bookmark").when(l.page).tick(l.starred),
                line(tr("Ajouter à la liste de lecture"), "Control+Shift+D", "readinglist").when(l.page),
                separator(),
                line(tr("Tous les favoris"), "", "bookmarks"),
            ],
        ),
        (
            tr("Onglet"),
            vec![
                line(tr("Onglet suivant"), "Control+Page_Down", "tabright").when(l.several_tabs),
                line(tr("Onglet précédent"), "Control+Page_Up", "tableft").when(l.several_tabs),
                separator(),
                line(tr("Épingler l'onglet"), "", "pintab").tick(l.pinned),
                line(tr("Dupliquer l'onglet"), "", "duplicatetab"),
                line(tr("Nouveau groupe d'onglets"), "", "newgroup"),
                line(tr("Deux pages côte à côte"), "Control+Shift+E", "split").tick(l.split),
                separator(),
                line(tr("Aperçu des onglets"), "Control+Shift+O", "overview"),
                line(tr("Rechercher dans les onglets"), "Control+Shift+A", "tabsearch"),
            ],
        ),
        (
            tr("Outils"),
            vec![
                line(tr("Assistant"), "Control+E", "ask"),
                line(tr("Résumer la page"), "Control+Shift+Y", "summary").when(l.page),
                separator(),
                line(tr("Mots de passe"), "", "passwords"),
                line(tr("Réglages de ce site…"), "", "site").when(l.page),
                separator(),
                line(tr("Simulateur mobile"), "Control+Shift+M", "devices"),
                line(tr("Inspecteur web"), "Control+Shift+I", "inspector").when(l.page),
                line(tr("Afficher le code source"), "Control+U", "source").when(l.page),
                separator(),
                line(tr("Paramètres"), "Control+comma", "settings"),
            ],
        ),
    ]
}

/// The number of a menu, and of a line in it: the same from one description
/// to the next, whatever is greyed or ticked. 0 is the bar itself.
fn menu_id(menu: usize) -> i32 {
    100 * (menu as i32 + 1)
}

fn line_id(menu: usize, place: usize) -> i32 {
    menu_id(menu) + 1 + place as i32
}

/// The line with this number, when it can be chosen.
fn action_of(l: &Look, id: i32) -> Option<&'static str> {
    let menu = usize::try_from(id / 100 - 1).ok()?;
    let place = usize::try_from(id % 100 - 1).ok()?;
    menus(l).get(menu)?.1.get(place).filter(|x| x.enabled && !x.action.is_empty()).map(|x| x.action)
}

/// The words of a line, a lone "_" doubled (it would mark a key to press).
fn escaped(label: &str) -> String {
    label.replace('_', "__")
}

/// "Control+Shift+T" as D-Bus menus carry it: a list of one shortcut, a list of keys.
fn shortcut(keys: &str) -> Variant {
    let one: Vec<&str> = keys.split('+').collect();
    vec![one].to_variant()
}

fn put(d: &VariantDict, wanted: &[String], name: &str, value: Variant) {
    if wanted.is_empty() || wanted.iter().any(|w| w == name) {
        d.insert_value(name, &value);
    }
}

/// The properties of an entry, those asked for only (`wanted` empty: all).
fn properties(l: &Look, id: i32, wanted: &[String]) -> Option<Variant> {
    let d = VariantDict::new(None);
    if id == 0 {
        put(&d, wanted, "children-display", "submenu".to_variant());
        return Some(d.end());
    }
    let all = menus(l);
    let (label, lines) = all.get(usize::try_from(id / 100 - 1).ok()?)?;
    if id % 100 == 0 {
        put(&d, wanted, "label", escaped(label).to_variant());
        put(&d, wanted, "children-display", "submenu".to_variant());
        return Some(d.end());
    }
    let x = lines.get(usize::try_from(id % 100 - 1).ok()?)?;
    if x.action.is_empty() {
        put(&d, wanted, "type", "separator".to_variant());
        return Some(d.end());
    }
    put(&d, wanted, "label", escaped(x.label).to_variant());
    if !x.enabled {
        put(&d, wanted, "enabled", false.to_variant());
    }
    if !x.keys.is_empty() {
        put(&d, wanted, "shortcut", shortcut(x.keys));
    }
    if let Some(on) = x.ticked {
        put(&d, wanted, "toggle-type", "checkmark".to_variant());
        put(&d, wanted, "toggle-state", i32::from(on).to_variant());
    }
    Some(d.end())
}

/// An entry and what is under it, `depth` levels down (-1: everything):
/// `(ia{sv}av)`.
fn layout(l: &Look, id: i32, depth: i32, wanted: &[String]) -> Option<Variant> {
    let props = properties(l, id, wanted)?;
    let all = menus(l);
    let children: Vec<i32> = match id {
        _ if depth == 0 => Vec::new(),
        0 => (0..all.len()).map(menu_id).collect(),
        _ if id % 100 == 0 => {
            let menu = (id / 100 - 1) as usize;
            (0..all.get(menu)?.1.len()).map(|k| line_id(menu, k)).collect()
        }
        _ => Vec::new(),
    };
    let under: Vec<Variant> = children.into_iter().filter_map(|c| layout(l, c, depth - 1, wanted)).map(|v| Variant::from_variant(&v)).collect();
    let under = Variant::array_from_iter_with_type(VariantTy::VARIANT, under);
    Some(Variant::tuple_from_iter([id.to_variant(), props, under]))
}

#[derive(Default)]
struct Menu {
    look: Look,
    language: &'static str,
    revision: u32,
    /// The bus it is published on (none: no menu bar asked for it).
    bus: Option<gio::DBusConnection>,
}

thread_local! {
    static MENU: RefCell<Menu> = RefCell::new(Menu::default());
}

fn look() -> Look {
    MENU.with(|m| m.borrow().look)
}

/// What the window in use shows now: the menu bar is told when it changed.
pub fn show(look: Look) {
    let changed = MENU.with(|m| {
        let mut m = m.borrow_mut();
        let language = crate::i18n::language();
        if m.look == look && m.language == language {
            return None;
        }
        (m.look, m.language) = (look, language);
        m.revision = m.revision.wrapping_add(1);
        m.bus.clone().map(|b| (b, m.revision))
    });
    if let Some((bus, revision)) = changed {
        let _ = bus.emit_signal(None, PATH, INTERFACE, "LayoutUpdated", Some(&(revision, 0i32).to_variant()));
    }
}

const XML: &str = r#"<node><interface name="com.canonical.dbusmenu">
<property name="Version" type="u" access="read"/><property name="TextDirection" type="s" access="read"/>
<property name="Status" type="s" access="read"/><property name="IconThemePath" type="as" access="read"/>
<method name="GetLayout"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="as" direction="in"/><arg type="u" direction="out"/><arg type="(ia{sv}av)" direction="out"/></method>
<method name="GetGroupProperties"><arg type="ai" direction="in"/><arg type="as" direction="in"/><arg type="a(ia{sv})" direction="out"/></method>
<method name="GetProperty"><arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
<method name="Event"><arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="in"/><arg type="u" direction="in"/></method>
<method name="EventGroup"><arg type="a(isvu)" direction="in"/><arg type="ai" direction="out"/></method>
<method name="AboutToShow"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
<method name="AboutToShowGroup"><arg type="ai" direction="in"/><arg type="ai" direction="out"/><arg type="ai" direction="out"/></method>
<signal name="LayoutUpdated"><arg type="u"/><arg type="i"/></signal>
<signal name="ItemsPropertiesUpdated"><arg type="a(ia{sv})"/><arg type="a(ias)"/></signal>
</interface></node>"#;

fn unknown(id: i32) -> glib::Error {
    glib::Error::new(gio::DBusError::InvalidArgs, &format!("no entry {id}"))
}

/// The answer to a call of the menu bar. (The bus daemon has checked the
/// types of the arguments against the description above.)
fn answer(method: &str, args: &Variant) -> Result<Option<Variant>, glib::Error> {
    let l = look();
    let bad = || glib::Error::new(gio::DBusError::InvalidArgs, "unexpected arguments");
    match method {
        "GetLayout" => {
            let (id, depth, wanted) = args.get::<(i32, i32, Vec<String>)>().ok_or_else(bad)?;
            let revision = MENU.with(|m| m.borrow().revision);
            let tree = layout(&l, id, depth, &wanted).ok_or_else(|| unknown(id))?;
            Ok(Some(Variant::tuple_from_iter([revision.to_variant(), tree])))
        }
        "GetGroupProperties" => {
            let (ids, wanted) = args.get::<(Vec<i32>, Vec<String>)>().ok_or_else(bad)?;
            // (no more answers than there are entries, whatever is asked)
            let ids = if ids.is_empty() { all_ids(&l) } else { ids };
            let list = ids.into_iter().take(1000).filter_map(|id| Some(Variant::tuple_from_iter([id.to_variant(), properties(&l, id, &wanted)?])));
            let ty = VariantTy::new("(ia{sv})").expect("a valid type");
            Ok(Some(Variant::tuple_from_iter([Variant::array_from_iter_with_type(ty, list)])))
        }
        "GetProperty" => {
            let (id, name) = args.get::<(i32, String)>().ok_or_else(bad)?;
            let props = properties(&l, id, std::slice::from_ref(&name)).ok_or_else(|| unknown(id))?;
            let value = VariantDict::new(Some(&props)).lookup_value(&name, None).ok_or_else(|| unknown(id))?;
            Ok(Some(Variant::tuple_from_iter([Variant::from_variant(&value)])))
        }
        "Event" => {
            event(&l, args.child_value(0).get().unwrap_or(-1), args.child_value(1).str().unwrap_or(""));
            Ok(None)
        }
        "EventGroup" => {
            for e in args.child_value(0).iter().take(100) {
                event(&l, e.child_value(0).get().unwrap_or(-1), e.child_value(1).str().unwrap_or(""));
            }
            Ok(Some((Vec::<i32>::new(),).to_variant()))
        }
        "AboutToShow" => Ok(Some((false,).to_variant())),
        "AboutToShowGroup" => Ok(Some((Vec::<i32>::new(), Vec::<i32>::new()).to_variant())),
        _ => Err(glib::Error::new(gio::DBusError::UnknownMethod, method)),
    }
}

fn all_ids(l: &Look) -> Vec<i32> {
    let lines = menus(l).iter().enumerate().flat_map(|(m, (_, x))| std::iter::once(menu_id(m)).chain((0..x.len()).map(move |k| line_id(m, k)))).collect::<Vec<_>>();
    std::iter::once(0).chain(lines).collect()
}

fn event(l: &Look, id: i32, what: &str) {
    if what == "clicked" {
        if let Some(action) = action_of(l, id) {
            crate::shell::command(action);
        }
    }
}

/// Publish the menus while the desktop has a menu bar that takes them.
pub fn start() {
    // (watched until Sanaga ends)
    gio::bus_watch_name(gio::BusType::Session, REGISTRAR, gio::BusNameWatcherFlags::NONE, |bus, _, _| register(&bus), |_, _| {});
}

fn register(bus: &gio::DBusConnection) {
    if MENU.with(|m| m.borrow().bus.is_none()) {
        let Some(info) = gio::DBusNodeInfo::for_xml(XML).ok().and_then(|n| n.lookup_interface(INTERFACE)) else { return };
        let object = bus
            .register_object(PATH, &info)
            .method_call(|_, _, _, _, method, args, call| match answer(method, &args) {
                Ok(out) => call.return_value(out.as_ref()),
                Err(e) => call.return_gerror(e),
            })
            .property(|_, _, _, _, name| match name {
                "Version" => 3u32.to_variant(),
                "TextDirection" => "ltr".to_variant(),
                "Status" => "normal".to_variant(),
                _ => Vec::<String>::new().to_variant(),
            })
            .build();
        if object.is_err() {
            return;
        }
        MENU.with(|m| m.borrow_mut().bus = Some(bus.clone()));
    }
    // (a window's number, for X11 desktops. Wayland has none: the menu bar
    // knows Sanaga's windows by its process.)
    let Ok(path) = glib::variant::ObjectPath::try_from(PATH) else { return };
    let args = (std::process::id(), path).to_variant();
    bus.call(Some(REGISTRAR), REGISTRAR_PATH, REGISTRAR, "RegisterWindow", Some(&args), None, gio::DBusCallFlags::NO_AUTO_START, 3000, None::<&gio::Cancellable>, |_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Look {
        Look { page: true, several_tabs: true, bookmarks_bar: true, ..Default::default() }
    }

    /// The description has the types the protocol asks for, and every menu
    /// and line is in it once.
    #[test]
    fn the_layout_is_well_formed() {
        let l = page();
        let tree = layout(&l, 0, -1, &[]).unwrap();
        assert_eq!(tree.type_().as_str(), "(ia{sv}av)");
        fn count(v: &Variant) -> usize {
            1 + v.child_value(2).iter().map(|c| count(&c.as_variant().unwrap())).sum::<usize>()
        }
        let ids = all_ids(&l);
        assert_eq!(count(&tree), ids.len());
        let unique: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len());
        // one level only, then nothing under it
        let bar = layout(&l, 0, 1, &[]).unwrap();
        assert_eq!(count(&bar), 1 + menus(&l).len());
        assert!(layout(&l, 9999, -1, &[]).is_none() && layout(&l, -5, -1, &[]).is_none());
    }

    #[test]
    fn lines_carry_their_keys_ticks_and_greys() {
        let l = page();
        let find = |what: &str| all_ids(&l).into_iter().find(|id| action_of(&Look { page: true, can_back: true, closed_tab: true, ..l }, *id) == Some(what)).unwrap();
        let of = |id: i32| VariantDict::new(Some(&properties(&l, id, &[]).unwrap()));
        let new = of(find("new"));
        assert_eq!(new.lookup::<Vec<Vec<String>>>("shortcut").unwrap(), Some(vec![vec!["Control".to_string(), "T".into()]]));
        assert_eq!(new.lookup::<bool>("enabled").unwrap(), None);
        let bar = of(find("bmbar"));
        assert_eq!(bar.lookup::<i32>("toggle-state").unwrap(), Some(1));
        // (nothing to go back to: greyed, and choosing it does nothing)
        let back = find("back");
        assert_eq!(of(back).lookup::<bool>("enabled").unwrap(), Some(false));
        assert_eq!(action_of(&l, back), None);
        // only what is asked for
        let some = VariantDict::new(Some(&properties(&l, find("new"), &["label".to_string()]).unwrap()));
        assert!(some.contains("label") && !some.contains("shortcut"));
    }

    #[test]
    fn calls_are_answered() {
        let layout = answer("GetLayout", &(0i32, -1i32, Vec::<String>::new()).to_variant()).unwrap().unwrap();
        assert_eq!(layout.type_().as_str(), "(u(ia{sv}av))");
        let props = answer("GetGroupProperties", &(vec![0i32, 101, 4242], Vec::<String>::new()).to_variant()).unwrap().unwrap();
        assert_eq!(props.type_().as_str(), "(a(ia{sv}))");
        assert_eq!(props.child_value(0).n_children(), 2);
        assert!(answer("GetProperty", &(101i32, "label").to_variant()).unwrap().is_some());
        assert!(answer("GetProperty", &(4242i32, "label").to_variant()).is_err());
        assert!(answer("GetLayout", &("x",).to_variant()).is_err());
        assert!(answer("Nothing", &().to_variant()).is_err());
        assert_eq!(answer("AboutToShow", &(100i32,).to_variant()).unwrap().unwrap().type_().as_str(), "(b)");
    }
}
