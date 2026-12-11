//! The menu bar.

use gtk4::gio;

/// Builds the menu. `recent` becomes the "Open Recent" submenu.
pub(super) fn menu(recent: &gio::Menu) -> gio::Menu {
    let menu = gio::Menu::new();
    let sections: [(&str, &[&[(&str, &str)]]); 5] = [
        (
            "_File",
            &[
                &[
                    ("_New…", "new"),
                    ("_Open…", "open"),
                    ("Open _Recent", "open-recent"),
                    ("_Save", "save"),
                    ("Save _As…", "save-as"),
                    ("Auto_save On/Off", "toggle-autosave"),
                    ("_Watch File for Changes On/Off", "toggle-watch"),
                ],
                &[
                    ("Export _Node…", "export-node"),
                    ("Export Node and S_ubnodes…", "export-subtree"),
                    ("Export _Whole Document…", "export-all"),
                ],
                &[("Open Settings _Folder", "open-config"), ("_Quit", "quit")],
            ],
        ),
        (
            "_Edit",
            &[
                &[("_Undo", "undo"), ("_Redo", "redo")],
                &[
                    ("_Delete Line", "delete-line"),
                    ("D_uplicate Line", "duplicate-line"),
                    ("Move Line U_p", "line-up"),
                    ("Move Line Do_wn", "line-down"),
                ],
                &[
                    ("_Find…", "find"),
                    ("R_eplace…", "replace"),
                    ("Find in _All Nodes…", "find-all"),
                    ("Find Ne_xt", "find-next"),
                    ("Find Pre_vious", "find-previous"),
                ],
            ],
        ),
        (
            "_Tree",
            &[
                &[
                    ("Add _Node…", "add-node"),
                    ("Add _Subnode…", "add-subnode"),
                    ("_Duplicate Node", "duplicate-node"),
                    ("_Properties…", "node-properties"),
                    ("De_lete Node", "delete-node"),
                    ("_Trash…", "trash"),
                ],
                &[
                    ("Move _Up", "node-up"),
                    ("Move Do_wn", "node-down"),
                    ("Move L_eft", "node-left"),
                    ("Move _Right", "node-right"),
                    ("Undo Mo_ve", "undo-move"),
                ],
                &[
                    ("E_xpand All", "expand-all"),
                    ("_Collapse All", "collapse-all"),
                    ("_Jump to Node…", "jump"),
                ],
            ],
        ),
        (
            "_View",
            &[
                &[
                    ("Show/Hide _Tree", "toggle-tree"),
                    ("Toggle _Focus", "toggle-focus"),
                ],
                &[
                    ("Line _Wrap", "toggle-wrap"),
                    ("Line _Numbers", "toggle-line-numbers"),
                    ("T_oolbar", "toggle-toolbar"),
                ],
                &[
                    ("_Automatic Theme", "theme-auto"),
                    ("Li_ght Theme", "theme-light"),
                    ("_Dark Theme", "theme-dark"),
                ],
                &[
                    ("Tree Icons: _Stars", "icons-stars"),
                    ("Tree Icons: _By Node Type", "icons-type"),
                    ("Tree Icons: Non_e", "icons-none"),
                ],
                &[
                    ("Zoom _In", "zoom-in"),
                    ("Zoom _Out", "zoom-out"),
                    ("_Reset Zoom", "zoom-reset"),
                ],
            ],
        ),
        ("_Help", &[&[("_About", "about")]]),
    ];
    for (title, groups) in sections {
        let sub = gio::Menu::new();
        for group in groups {
            let section = gio::Menu::new();
            for (label, action) in group.iter() {
                if *action == "open-recent" {
                    section.append_submenu(Some(label), recent);
                } else {
                    section.append(Some(label), Some(&format!("win.{action}")));
                }
            }
            sub.append_section(None, &section);
        }
        menu.append_submenu(Some(title), &sub);
    }
    menu
}
