//! The share menu, as on Android: a link or a text goes to Messages,
//! Novagram, Mail or a chat app installed in Android (WhatsApp, Signal,
//! Telegram...), or is copied.

use slint::{ComponentHandle, ModelRc, VecModel};

use crate::controller::{self, Shared};
use crate::{AppWindow, MailG, Msg, ShareG, Shell};

/// Android apps that take a shared text, in this order when installed
const ANDROID: &[&str] = &[
    "com.whatsapp", "com.whatsapp.w4b", "org.thoughtcrime.securesms", "org.telegram.messenger", "org.telegram.messenger.web",
    "org.thunderdog.challegram", "com.facebook.orca", "com.instagram.android", "com.discord", "com.viber.voip",
    "jp.naver.line.android", "im.vector.app", "com.google.android.gm", "com.google.android.apps.messaging", "com.Slack",
    "com.microsoft.teams", "com.twitter.android", "com.reddit.frontpage",
];

/// Opens the menu for a title (subject of a mail) and a text or a link
pub fn share(ui: &AppWindow, title: &str, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    let cat = controller::catalog();
    let mut ids: Vec<String> = vec!["messages".into()];
    if cat.iter().any(|(id, ..)| id == "novagram") {
        ids.push("novagram".into());
    }
    ids.push("mail".into());
    for pkg in ANDROID {
        if cat.iter().any(|(id, _, android, _)| *android && id == pkg) {
            ids.push(pkg.to_string());
        }
    }
    let targets = controller::entries_for(ui, &ids);
    let g = ui.global::<ShareG>();
    g.set_title(title.into());
    g.set_text(text.into());
    g.set_targets(ModelRc::new(VecModel::from(targets)));
    g.set_open(true);
}

fn open_app(ui: &AppWindow, id: &str) {
    let w = ui.window().size().to_logical(ui.window().scale_factor());
    ui.global::<Shell>().invoke_open_app(id.into(), w.width / 2.0 - 28.0, w.height / 2.0 - 28.0, 56.0);
}

pub fn wire(ui: &AppWindow, _st: &Shared) {
    let g = ui.global::<ShareG>();
    g.on_share(|title, text| {
        if let Some(ui) = controller::ui_handle() {
            share(&ui, &title, &text);
        }
    });
    g.on_copy(|| {
        let Some(ui) = controller::ui_handle() else { return };
        let g = ui.global::<ShareG>();
        controller::clip_copied(&g.get_text());
        g.set_open(false);
        controller::toast(&ui, "Copied");
    });
    g.on_pick(|id| {
        let Some(ui) = controller::ui_handle() else { return };
        let g = ui.global::<ShareG>();
        let text = g.get_text().to_string();
        let title = g.get_title().to_string();
        g.set_open(false);
        match id.as_str() {
            "messages" => {
                let m = ui.global::<Msg>();
                m.invoke_close_thread();
                m.set_draft(text.into());
                m.set_share_gen(m.get_share_gen() + 1);
                open_app(&ui, "messages");
            }
            "mail" => {
                let m = ui.global::<MailG>();
                m.set_c_to("".into());
                m.set_c_cc("".into());
                m.set_c_bcc("".into());
                m.set_c_subject(title.into());
                m.set_c_body(text.into());
                m.set_c_gen(m.get_c_gen() + 1);
                m.set_composing(true);
                open_app(&ui, "mail");
            }
            "novagram" => {
                // Novagram asks which chat; the text waits in its box
                open_app(&ui, "novagram");
                #[cfg(feature = "native")]
                crate::ctl_novagram::share(&ui, &text, Vec::new());
                #[cfg(not(feature = "native"))]
                controller::clip_copied(&text);
            }
            pkg => {
                open_app(&ui, pkg);
                let pkg = pkg.to_string();
                std::thread::spawn(move || {
                    // a moment for the app to be in front, then Android's own share
                    std::thread::sleep(std::time::Duration::from_millis(800));
                    if !crate::system::helper(&["android", "share", &pkg, &text]) {
                        controller::toast_any("This app did not take it. The text is copied: paste it there");
                        let t = text.clone();
                        let _ = slint::invoke_from_event_loop(move || controller::clip_copied(&t));
                    }
                });
            }
        }
    });
}
