//! Main-thread AppKit adapter. Adds no method to winit's delegate or to any class it did not
//! make; the Dock menu, which AppKit reads from the app delegate only, is therefore not offered.
use super::{Description, Location, MenuError};
use std::{cell::Cell, sync::Arc};
use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id, mutability, sel, rc::Retained};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};

type Sink = Arc<dyn Fn(&str) + Send + Sync>;
struct Action { id: String, enabled: bool, keys_first: bool, sink: Sink }
declare_class!(
    struct MenuTarget;
    unsafe impl ClassType for MenuTarget {
        type Super = NSObject;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "RuneNativeMenuTarget";
    }
    impl DeclaredClass for MenuTarget { type Ivars = Action; }
    unsafe impl MenuTarget {
        #[method(runeMenuAction:)]
        fn perform(&self, _sender: &NSMenuItem) {
            let Action { id, enabled, keys_first, sink } = self.ivars();
            if *enabled && std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let (id, sink) = (id.clone(), sink.clone());
                let run: Arc<dyn Fn() + Send + Sync> = Arc::new(move || sink(&id));
                if !*keys_first || !super::standard_macos::defer_key(run.clone()) { run(); }
            })).is_err() { eprintln!("rune: native menu callback panicked"); }
        }
        #[method(validateMenuItem:)]
        fn validate(&self, _sender: &NSMenuItem) -> bool { self.ivars().enabled }
    }
);

thread_local! {
    static OWNED: Cell<bool> = const { Cell::new(false) };
}

/// The jump list as the Dock menu is not offered: AppKit reads it from the app delegate only.
pub(crate) fn set_jump_menu(_list: &crate::jump_list::JumpList) {}

pub(super) struct Native {
    mtm: MainThreadMarker,
    entries: Vec<(Retained<NSMenu>, Retained<NSMenuItem>)>,
    /// Submenu items it made, in their parent menus (deepest last).
    subs: Vec<(Retained<NSMenu>, Retained<NSMenuItem>)>,
    /// Top-level menus it made, in their menu bars.
    tops: Vec<(Retained<NSMenu>, Retained<NSMenuItem>)>,
    targets: Vec<Retained<MenuTarget>>,
    /// Native items hidden behind one of its own (`MenuItem::instead_of`).
    hidden: Vec<Retained<NSMenuItem>>,
}
impl Native {
    pub(super) fn new() -> Result<Self, MenuError> {
        let mtm = MainThreadMarker::new().ok_or_else(|| MenuError::Backend("menus require the main thread".into()))?;
        if OWNED.with(|owned| owned.replace(true)) { return Err(MenuError::InUse); }
        Ok(Self { mtm, entries: Vec::new(), subs: Vec::new(), tops: Vec::new(), targets: Vec::new(), hidden: Vec::new() })
    }
    fn clear(&mut self) {
        for (menu, item) in self.entries.drain(..) {
            // SAFETY: AppKit's target is non-retaining. Clear it before releasing our target,
            // even if a currently tracking menu keeps the removed item alive.
            unsafe { item.setTarget(None); item.setAction(None); menu.removeItem(&item); }
        }
        // The submenu items leave their parents deepest first, empty, before the tops go.
        // SAFETY: as the entries above, main-thread menus this `Native` owns.
        for (menu, item) in self.subs.drain(..).rev() { unsafe { menu.removeItem(&item); } }
        // A menu the standard items joined stays for them.
        for (root, top) in self.tops.drain(..) { super::default_macos::remove_top_if_empty(&root, &top); }
        self.targets.clear();
        // SAFETY: main thread; retained native items.
        for item in self.hidden.drain(..) { unsafe { item.setHidden(false); } }
        super::default_macos::sync_standard(&NSApplication::sharedApplication(self.mtm));
    }
    pub(super) fn set(&mut self, descriptions: &[Description], sink: Sink) -> Result<(), MenuError> {
        // SAFETY: self carries a main-thread marker. All menus/items are owned here or
        // retained from AppKit, indices are bounded, and targets outlive their items.
        unsafe {
        let app = NSApplication::sharedApplication(self.mtm);
        if descriptions.iter().any(|d| d.location == Location::Dock) {
            return Err(MenuError::Backend("the Dock menu needs a method on the app delegate, which Rune does not add to winit's".into()));
        }
        // Construct all targets before removing the previous snapshot.
        let prepared: Vec<_> = descriptions.iter().map(|d| {
            if d.separator { return (d, NSMenuItem::separatorItem(self.mtm), None); }
            // SAFETY: NSObject initialization follows set_ivars; the main-thread target is
            // kept alive until its menu item is removed and its non-retaining target cleared.
            let target: Retained<MenuTarget> = msg_send_id![super(self.mtm.alloc().set_ivars(Action {
                id: d.id.clone(), enabled: d.enabled, keys_first: d.keys_first, sink: sink.clone(),
            })), init];
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(self.mtm.alloc(),
                &NSString::from_str(&d.title), Some(sel!(runeMenuAction:)), &NSString::from_str(""));
            item.setTarget(Some(&target));
            item.setEnabled(d.enabled);
            item.setState(if d.checked { 1 } else { 0 });
            super::set_key_equivalent(&item, d.equivalent.as_ref());
            (d, item, Some(target))
        }).collect();
        self.clear();
        super::default_macos::adding(&app, || {
            let mut app_index = 0;
            // Items placed so far by id, and the last one placed after each anchor.
            let mut placed: Vec<(&str, Retained<NSMenuItem>)> = Vec::new();
            let mut chained: Vec<(&str, Retained<NSMenuItem>)> = Vec::new();
            // Submenus made for this snapshot, by their full path, reused by later items.
            let mut made: Vec<(Vec<String>, Retained<NSMenu>)> = Vec::new();
            for (d, item, target) in prepared {
                let location = &d.location;
                let menu = {
                    let root = super::ensure_default_menu(&app);
                    // An app-supplied empty root is preserved. Reserve its first slot for
                    // the app menu even when a named-menu item appears first in the snapshot.
                    if root.numberOfItems() == 0 { self.add_top(&root, "Application"); }
                    match location {
                        Location::App => {
                            if let Some(first) = (root.numberOfItems() > 0).then(|| root.itemAtIndex(0)).flatten().and_then(|i| i.submenu()) { first }
                            else { self.add_top(&root, "Application") }
                        }
                        Location::Path(path) => {
                            let (name, rest) = path.split_first().expect("validate refuses an empty menu path");
                            let existing = (0..root.numberOfItems()).filter_map(|i| root.itemAtIndex(i))
                                .find(|i| super::default_macos::name(i) == *name).and_then(|i| i.submenu());
                            let mut menu = existing.unwrap_or_else(|| self.add_top(&root, name));
                            let mut prefix = vec![name.clone()];
                            for segment in rest {
                                prefix.push(segment.clone());
                                let at = made.iter().position(|(made_path, _)| *made_path == prefix);
                                menu = if let Some(at) = at {
                                    made[at].1.clone()
                                } else {
                                    let submenu = NSMenu::new(self.mtm);
                                    submenu.setTitle(&NSString::from_str(segment));
                                    let entry = NSMenuItem::new(self.mtm);
                                    entry.setTitle(&NSString::from_str(segment));
                                    entry.setSubmenu(Some(&submenu));
                                    menu.addItem(&entry);
                                    self.subs.push((menu.clone(), entry));
                                    made.push((prefix.clone(), submenu.clone()));
                                    submenu
                                };
                            }
                            menu
                        }
                        Location::Dock => unreachable!(),
                    }
                };
                if d.replaces && let Some(native) = d.after.as_deref().and_then(|a| native_index(&menu, a)).and_then(|i| menu.itemAtIndex(i)) {
                    native.setHidden(true);
                    self.hidden.push(native);
                }
                let anchor = d.after.as_deref().and_then(|a| anchor_index(&menu, a, &placed, &chained).map(|i| (a, i)));
                if let Some((a, index)) = anchor {
                    menu.insertItem_atIndex(&item, index + 1);
                    chained.retain(|(c, _)| *c != a);
                    chained.push((a, item.clone()));
                } else if *location == Location::App {
                    // App items follow the app menu's About item, where AppKit apps list Check
                    // for Updates… and Settings…; an app menu without one takes them first.
                    let first = (menu.numberOfItems() > 0).then(|| menu.itemAtIndex(0)).flatten();
                    let about = first.and_then(|i| i.action()) == Some(sel!(orderFrontStandardAboutPanel:));
                    menu.insertItem_atIndex(&item, app_index + isize::from(about));
                    app_index += 1;
                } else {
                    menu.addItem(&item);
                }
                if !d.separator { placed.push((&d.id, item.clone())); }
                self.entries.push((menu, item)); self.targets.extend(target);
            }
        });
        crate::quit::claim_menu_items(&app);
        // Each menu reads the app's way; the bar keeps the system's order of its menus.
        if let Some(root) = app.mainMenu() {
            for top in (0..root.numberOfItems()).filter_map(|i| root.itemAtIndex(i)).filter_map(|i| i.submenu()) {
                super::set_layout_direction(&top);
            }
        }
        Ok(())
        }
    }
    fn add_top(&mut self, root: &Retained<NSMenu>, name: &str) -> Retained<NSMenu> {
        let (top, menu) = super::default_macos::add_top(self.mtm, root, name);
        self.tops.push((root.clone(), top));
        menu
    }
}

/// Where `MenuItem::after`'s `anchor` is in `menu`: the last item already placed after it, else
/// this app's item with that id, else a native item with that AppKit action.
fn anchor_index(menu: &NSMenu, anchor: &str, placed: &[(&str, Retained<NSMenuItem>)], chained: &[(&str, Retained<NSMenuItem>)]) -> Option<isize> {
    // SAFETY: reading retained menus and items on the main thread, as `Native::set` does.
    unsafe {
        let index_of = |item: &NSMenuItem| Some(menu.indexOfItem(item)).filter(|&i| i >= 0);
        let find = |list: &[(&str, Retained<NSMenuItem>)]| list.iter().filter(|(a, _)| *a == anchor).find_map(|(_, item)| index_of(item));
        find(chained).or_else(|| find(placed)).or_else(|| native_index(menu, anchor))
    }
}

/// Where the native item with the AppKit action `action` is in `menu`.
fn native_index(menu: &NSMenu, action: &str) -> Option<isize> {
    // SAFETY: as `anchor_index`.
    unsafe { (0..menu.numberOfItems()).find(|&i| menu.itemAtIndex(i).and_then(|item| item.action()).is_some_and(|a| a.name() == action)) }
}
impl Drop for Native {
    fn drop(&mut self) {
        self.clear();
        OWNED.with(|owned| owned.set(false));
    }
}
