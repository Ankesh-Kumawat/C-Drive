// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Cloudinary Settings page: connect accounts (stored securely in Windows Credential Manager),
//! open connected libraries, or disconnect them.

use std::borrow::Cow;

use arke_core::NavKind;
use arke_core::remote::{RemoteUrl, Scheme};
use gpui::{AnyElement, ClickEvent, Context, div, prelude::*};

use super::Page;
use super::rows::{card, text_button};
use crate::assets::Icon;
use crate::components::Button;
use crate::net_dialog::NetDialogKind;
use crate::settings::SettingsStore;
use crate::theme;

/// Card to connect a new Cloudinary account via the Network dialog (defaults to Cloudinary).
pub(super) fn connect_account(p: &Page<'_>, cx: &mut Context<super::SettingsPanel>) -> AnyElement {
    let ws = p.panel.workspace.clone();
    card(
        Icon::Globe,
        "Connect Cloudinary account",
        Some(Cow::Borrowed(
            "Add a Cloud name, API key, and API secret (stored locally in Windows Credential Manager)",
        )),
        text_button(
            "cloudinary-connect-btn",
            "Connect",
            cx.listener(move |_, _: &ClickEvent, window, cx| {
                let _ = ws.update(cx, |ws, cx| {
                    ws.open_net_dialog(
                        NetDialogKind::Map {
                            letters: Vec::new(),
                        },
                        None,
                        window,
                        cx,
                    );
                });
            }),
        ),
    )
}

/// Lists all connected Cloudinary accounts with Open and Disconnect actions.
pub(super) fn accounts_list(p: &Page<'_>, cx: &mut Context<super::SettingsPanel>) -> AnyElement {
    let accounts: Vec<(String, std::path::PathBuf)> = p
        .s
        .remote_places
        .iter()
        .filter_map(|place| {
            let url = RemoteUrl::from_path(&place.url)?;
            (url.scheme == Scheme::Cloudinary).then(|| (url.host.clone(), place.url.clone()))
        })
        .collect();

    if accounts.is_empty() {
        return card(
            Icon::Info,
            "No Cloudinary accounts connected",
            Some(Cow::Borrowed(
                "Click Connect above to sign in with your Cloud name, API key, and API secret.",
            )),
            div().into_any_element(),
        );
    }

    let mut rows = Vec::with_capacity(accounts.len());
    for (ix, (name, url)) in accounts.into_iter().enumerate() {
        let parsed = RemoteUrl::from_path(&url);
        let usage = {
            let map = p.panel.cloudinary_usage.borrow();
            map.get(&name).cloned()
        };
        if usage.is_none()
            && let Some(parsed_url) = parsed.clone()
            && let Some(remotes) = p
                .panel
                .workspace
                .upgrade()
                .map(|ws| std::sync::Arc::clone(&ws.read(cx).services.remotes))
        {
            p.panel
                .cloudinary_usage
                .borrow_mut()
                .insert(name.clone(), None);
            let cloud_key = name.clone();
            let (tx, rx) = flume::bounded(1);
            crate::platform::spawn_thread("cloudinary-usage", move || {
                let _ = tx.send(remotes.cloudinary_usage(&parsed_url));
            });
            cx.spawn(async move |panel, cx| {
                if let Ok(Ok(u)) = rx.recv_async().await {
                    let _ = panel.update(cx, |panel, cx| {
                        panel.cloudinary_usage.borrow_mut().insert(cloud_key, Some(u));
                        cx.notify();
                    });
                }
            })
            .detach();
        }

        let key_part = parsed
            .as_ref()
            .and_then(|u| u.user.as_deref())
            .map(|key| format!("API key: {key}"))
            .unwrap_or_else(|| url.display().to_string());

        let subtitle = match usage.flatten() {
            Some(u) => {
                let gb = 1024.0 * 1024.0 * 1024.0;
                let used_gb = u.used_bytes as f64 / gb;
                let limit_gb = (u.limit_bytes as f64 / gb).max(1.0);
                format!(
                    "{used_gb:.2} GB / {limit_gb:.0} GB used  ({:.2} / {:.0} credits)  •  {key_part}",
                    u.credits_used, u.credits_limit
                )
            }
            None => format!("Checking storage quota...  •  {key_part}"),
        };

        let ws_open = p.panel.workspace.clone();
        let url_open = url.clone();
        let ws_forget = p.panel.workspace.clone();
        let url_forget = url.clone();

        let controls = div()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .child(
                Button::new(("cloudinary-open", ix), "Open")
                    .in_row()
                    .key_stop()
                    .on_click(cx.listener(move |_, _: &ClickEvent, window, cx| {
                        let ws_open = ws_open.clone();
                        let url_open = url_open.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = ws_open.update(cx, |ws, cx| {
                                ws.close_settings(&super::CloseSettings, window, cx);
                                ws.active_view().update(cx, |v, cx| {
                                    v.navigate(url_open, NavKind::New, cx);
                                });
                            });
                        });
                    })),
            )
            .child(
                Button::new(("cloudinary-disconnect", ix), "Disconnect")
                    .in_row()
                    .key_stop()
                    .on_click(cx.listener(move |_, _: &ClickEvent, _window, cx| {
                        let url_forget = url_forget.clone();
                        SettingsStore::global(cx).update(cx, |s, cx| {
                            s.update(|st| st.forget_remote_place(&url_forget), cx);
                        });
                        let _ = ws_forget.update(cx, |ws, _cx| {
                            if let Some(parsed) = RemoteUrl::from_path(&url_forget) {
                                ws.services.remotes.forget(&parsed);
                            }
                        });
                    })),
            )
            .into_any_element();

        rows.push(card(Icon::NetWebdav, name, Some(Cow::Owned(subtitle)), controls));
    }

    div()
        .flex()
        .flex_col()
        .gap(theme::s_8())
        .children(rows)
        .into_any_element()
}
