//! The macOS menu bar with the standard items: an item placed before one of the Mac's own, a
//! standard item an app's item stands in for, items that send AppKit's actions to the first
//! responder, a key equivalent naming the character it types, and AppKit's Help menu. AppKit
//! menus need the main thread: each test re-runs on it (`testing::on_main`).

use super::*;

#[test]
fn macos_items_go_before_the_macs_own_and_stand_in_for_standard_items() { crate::testing::on_main(); }

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn macos_items_go_before_the_macs_own_and_stand_in_for_standard_items_on_main(mtm: objc2::MainThreadMarker) {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSEventModifierFlags, NSMenu, NSMenuItem};
    use objc2::{ClassType, rc::Retained, sel};

    let _labels = crate::labels::test_lock();
    crate::set_labels(|_| None);
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.setMainMenu(None);
    default_macos::add_standard(&app);

    let shortcut = |s: &str| s.parse::<Shortcut>().unwrap();
    let nothing = |_: &mut (), _: &mut Tx| {};
    let items: Vec<MenuItem<()>> = vec![
        MenuItem::with_action("Close Tab", nothing).id("close-tab").menu("File").key_equivalent(shortcut("cmd+w")).instead_of("performClose:"),
        MenuItem::responder("Paste and Match Style", "pasteAsPlainText:")
            .key_equivalent(shortcut("alt+shift+cmd+v"))
            .view_key(shortcut("cmd+v"))
            .menu("Edit")
            .after("paste:"),
        MenuItem::responder("Delete", "delete:").view_key(shortcut("delete")).menu("Edit").after("paste:"),
        MenuItem::writing_tools().menu("Edit").after("selectAll:"),
        MenuItem::with_action("Zoom In", nothing).menu("View").key_equivalent(shortcut("cmd+equal").typing('+')),
        MenuItem::with_action("Downloads", nothing).menu("Window").before("arrangeInFront:"),
        MenuItem::with_action("Extensions", nothing).menu("Window").before("arrangeInFront:"),
        MenuItem::separator().menu("Window").before("arrangeInFront:"),
        MenuItem::with_action("Keyboard Shortcuts", nothing).menu("Help"),
    ];
    let mut actions = Vec::new();
    let descriptions: Vec<_> = items.into_iter().map(|i| i.split(&mut actions)).collect();
    validate(&descriptions).unwrap();
    let mut native = macos::Native::new().unwrap();
    native.set(&descriptions, Arc::new(|_: &str| {})).unwrap();

    let root = app.mainMenu().expect("the menu bar");
    let top = |name: &str| -> Retained<NSMenu> {
        (0..root.numberOfItems()).filter_map(|i| root.itemAtIndex(i)).find(|i| default_macos::name(i) == name).and_then(|i| i.submenu()).unwrap_or_else(|| panic!("{name}"))
    };
    let entries = |menu: &NSMenu| -> Vec<Retained<NSMenuItem>> { (0..menu.numberOfItems()).filter_map(|i| menu.itemAtIndex(i)).collect() };
    // What a menu shows: each item by its action, or its title for an app's own, and "—" a line.
    let shown = |menu: &NSMenu| -> Vec<String> {
        entries(menu).iter().filter(|i| !i.isHidden()).map(|i| {
            if i.isSeparatorItem() { return "—".to_owned(); }
            match i.action().map(|a| a.name().to_string_lossy().into_owned()) {
                Some(a) if a != "runeMenuAction:" => a,
                _ => i.title().to_string(),
            }
        }).collect()
    };

    // Before Bring All to Front: after the Mac's own items, a line after them.
    let window = top("Window");
    assert_eq!(shown(&window), ["performMiniaturize:", "performZoom:", "—", "Downloads", "Extensions", "—", "arrangeInFront:"]);
    // Window › Close leaves while Close Tab stands in for it, with its ⌘W.
    let close = entries(&window).into_iter().find(|i| i.action() == Some(sel!(performClose:))).expect("Close stays, hidden");
    assert!(close.isHidden());
    assert_eq!(close.keyEquivalent().to_string(), "");

    // Paste and Match Style and Delete after Paste, in the order given, sent to the first responder.
    let edit = top("Edit");
    let edit_shown = shown(&edit);
    let paste = edit_shown.iter().position(|a| a == "paste:").unwrap();
    assert_eq!(edit_shown[paste..paste + 4], ["paste:", "pasteAsPlainText:", "delete:", "selectAll:"]);
    let paste_plain = entries(&edit).into_iter().find(|i| i.action() == Some(sel!(pasteAsPlainText:))).unwrap();
    assert!(paste_plain.target().is_none(), "the first responder's");
    assert_eq!(paste_plain.title().to_string(), "Paste and Match Style");
    assert_eq!(paste_plain.keyEquivalent().to_string(), "v");
    let all = NSEventModifierFlags::Option | NSEventModifierFlags::Shift | NSEventModifierFlags::Command;
    assert_eq!(paste_plain.keyEquivalentModifierMask(), all);

    // AppKit's own Writing Tools submenu after Select All, each tool sent to the first responder.
    let after_select_all = edit_shown.iter().position(|a| a == "selectAll:").unwrap() + 1;
    let writing_tools = entries(&edit).into_iter().filter(|i| !i.isHidden()).nth(after_select_all).expect("an item after Select All");
    if NSMenuItem::class().metaclass().responds_to(sel!(writingToolsItems)) {
        assert_eq!(writing_tools.title().to_string(), "Writing Tools");
        let tools = writing_tools.submenu().expect("a submenu");
        let first = tools.itemAtIndex(0).expect("Show Writing Tools");
        assert_eq!(first.action(), Some(sel!(showWritingTools:)));
        assert!(first.target().is_none(), "the first responder's");
    }

    // Zoom In shows ⌘+, not ⌘=.
    let zoom_in = entries(&top("View")).into_iter().find(|i| i.title().to_string() == "Zoom In").unwrap();
    assert_eq!((zoom_in.keyEquivalent().to_string(), zoom_in.keyEquivalentModifierMask()), ("+".to_owned(), NSEventModifierFlags::Command));

    // AppKit's Help menu, where macOS puts its search field.
    let help = top("Help");
    assert!(app.helpMenu().is_some_and(|m| std::ptr::eq(&*m, &*help)), "the Help menu is AppKit's");

    // Without the app's items, Close and its ⌘W come back, and the Help menu goes.
    drop(native);
    assert!(!close.isHidden());
    assert_eq!(close.keyEquivalent().to_string(), "w");
    assert!(app.helpMenu().is_none(), "no Help menu left");
    assert!(!shown(&window).contains(&"Downloads".to_owned()));
    app.setMainMenu(None);
}

#[cfg(target_os = "macos")]
crate::testing::register_main_thread_tests! {
    macos_items_go_before_the_macs_own_and_stand_in_for_standard_items => macos_items_go_before_the_macs_own_and_stand_in_for_standard_items_on_main,
}
