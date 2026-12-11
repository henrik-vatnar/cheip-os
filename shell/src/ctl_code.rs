//! Code inside the shell: the editor and terminal whose files live in
//! apps/code. Here only what ties it to the system: the folder picker, the
//! keyboard's clipboard, the Share sheet, the network switch.
#[path = "../../apps/code/src/ai.rs"]
mod ai;
#[path = "../../apps/code/src/buffer.rs"]
mod buffer;
#[path = "../../apps/code/src/lint.rs"]
mod lint;
#[path = "../../apps/code/src/syntax.rs"]
mod syntax;
#[path = "../../apps/code/src/term.rs"]
mod term;
#[path = "../../apps/code/src/ui.rs"]
mod ui;

pub type Win = crate::AppWindow;

pub fn wire(ui: &Win) {
    let _ = ui::HOST.set(ui::Host {
        tr: crate::i18n::tr,
        pick_folder: |ui, answer| {
            crate::ctl_pick::ask(ui, &crate::i18n::tr("Open a folder"), true, false, "", move |v| answer(v.and_then(|v| v.into_iter().next())));
        },
        copy: crate::controller::clip_copied,
        paste: crate::controller::clip_latest,
        share: |ui, title, text| crate::ctl_share::share(ui, title, text),
        net_ok: || crate::perms::allowed("code", "net"),
    });
    ui::wire(ui);
}

/// Uninstalled: the terminal stops, the settings (with the AI key) go
pub fn forget() {
    ui::stop();
    if let Some(h) = std::env::var_os("HOME") {
        let _ = std::fs::remove_dir_all(std::path::PathBuf::from(h).join(".config/cheip-code"));
    }
}

/// The sample work, for the pictures (screens)
pub fn preview(ui: &Win, mode: &str) {
    ui::demo(ui, mode);
}
