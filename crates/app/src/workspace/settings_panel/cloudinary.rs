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
use crate::components::{Button, Checkbox};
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
                let mb = 1024.0 * 1024.0;
                let used_gb = u.used_bytes as f64 / gb;
                let limit_gb = (u.limit_bytes as f64 / gb).max(1.0);
                let storage_mb = u.storage_bytes as f64 / mb;
                let bw_mb = u.bandwidth_bytes as f64 / mb;
                format!(
                    "{used_gb:.2} / {limit_gb:.0} GB ({:.2} / {:.0} credits)  •  Storage: {storage_mb:.1} MB  •  Bandwidth: {bw_mb:.1} MB  •  {key_part}",
                    u.credits_used, u.credits_limit
                )
            }
            None => format!("Checking storage & bandwidth quota...  •  {key_part}"),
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

/// Manages Upload Presets (list, create signed/unsigned presets, delete) for the connected
/// Cloudinary account.
pub(super) fn upload_presets(
    p: &Page<'_>,
    cx: &mut Context<super::SettingsPanel>,
) -> AnyElement {
    let first_account = p
        .s
        .remote_places
        .iter()
        .find_map(|place| {
            let url = RemoteUrl::from_path(&place.url)?;
            (url.scheme == Scheme::Cloudinary).then_some(url)
        });
    let Some(parsed_url) = first_account else {
        return div().into_any_element();
    };
    let cloud_name = parsed_url.host.clone();
    let presets = p.panel.cloudinary_presets.borrow().get(&cloud_name).cloned();
    if presets.is_none()
        && let Some(remotes) = p
            .panel
            .workspace
            .upgrade()
            .map(|ws| std::sync::Arc::clone(&ws.read(cx).services.remotes))
    {
        p.panel
            .cloudinary_presets
            .borrow_mut()
            .insert(cloud_name.clone(), None);
        let key = cloud_name.clone();
        let url_clone = parsed_url.clone();
        let (tx, rx) = flume::bounded(1);
        crate::platform::spawn_thread("cloudinary-presets", move || {
            let _ = tx.send(remotes.cloudinary_presets(&url_clone));
        });
        cx.spawn(async move |panel, cx| {
            if let Ok(Ok(list)) = rx.recv_async().await {
                let _ = panel.update(cx, |panel, cx| {
                    panel.cloudinary_presets.borrow_mut().insert(key, Some(list));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    let unsigned = p.panel.preset_unsigned.get();
    let status = p.panel.preset_status.borrow().clone();
    let url_create = parsed_url.clone();
    let cloud_create = cloud_name.clone();

    let create_row = div()
        .p(theme::s_12())
        .rounded(theme::r_8())
        .bg(theme::card())
        .border_1()
        .border_color(theme::line())
        .flex()
        .flex_col()
        .gap(theme::s_8())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(theme::fs_13())
                        .font_weight(theme::FW_STRONG)
                        .child(format!("Upload Presets ({cloud_name})")),
                )
                .children(status.map(|msg| {
                    div()
                        .text_size(theme::fs_12())
                        .text_color(theme::text_muted())
                        .child(msg)
                })),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme::s_8())
                .child(div().flex_1().child(p.panel.preset_name_input.clone()))
                .child(div().flex_1().child(p.panel.preset_folder_input.clone()))
                .child({
                    let panel = cx.entity().downgrade();
                    Checkbox::new("preset-unsigned", "Unsigned", unsigned)
                        .key_stop()
                        .on_toggle(move |checked, _, cx| {
                            let _ = panel.update(cx, |this, cx| {
                                this.preset_unsigned.set(checked);
                                cx.notify();
                            });
                        })
                })
                .child(
                    Button::new("preset-create-btn", "Create")
                        .in_row()
                        .key_stop()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let name = this.preset_name_input.read(cx).text().trim().to_owned();
                            let folder = this.preset_folder_input.read(cx).text().trim().to_owned();
                            if name.is_empty() {
                                *this.preset_status.borrow_mut() =
                                    Some("Enter a preset name".to_owned());
                                cx.notify();
                                return;
                            }
                            let Some(remotes) = this
                                .workspace
                                .upgrade()
                                .map(|ws| std::sync::Arc::clone(&ws.read(cx).services.remotes))
                            else {
                                return;
                            };
                            let unsigned = this.preset_unsigned.get();
                            let url_c = url_create.clone();
                            let cloud_c = cloud_create.clone();
                            *this.preset_status.borrow_mut() = Some("Creating...".to_owned());
                            cx.notify();
                            let (tx, rx) = flume::bounded(1);
                            crate::platform::spawn_thread("cloudinary-create-preset", move || {
                                let res = remotes.create_cloudinary_preset(
                                    &url_c,
                                    &name,
                                    unsigned,
                                    &folder,
                                );
                                let _ = tx.send(res);
                            });
                            cx.spawn(async move |panel, cx| {
                                if let Ok(res) = rx.recv_async().await {
                                    let _ = panel.update(cx, |panel, cx| {
                                        match res {
                                            Ok(()) => {
                                                panel.preset_name_input.update(cx, |i, cx| i.set_text("", cx));
                                                panel.preset_folder_input.update(cx, |i, cx| i.set_text("", cx));
                                                panel.cloudinary_presets.borrow_mut().remove(&cloud_c);
                                                *panel.preset_status.borrow_mut() =
                                                    Some("Preset created".to_owned());
                                            }
                                            Err(e) => {
                                                *panel.preset_status.borrow_mut() =
                                                    Some(format!("Error: {e}"));
                                            }
                                        }
                                        cx.notify();
                                    });
                                }
                            })
                            .detach();
                        })),
                ),
        );

    let mut list_rows: Vec<AnyElement> = Vec::new();
    match presets.flatten() {
        None => {
            list_rows.push(
                div()
                    .px(theme::s_8())
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child("Loading upload presets...")
                    .into_any_element(),
            );
        }
        Some(items) if items.is_empty() => {
            list_rows.push(
                div()
                    .px(theme::s_8())
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child("No upload presets found.")
                    .into_any_element(),
            );
        }
        Some(items) => {
            for (ix, preset) in items.into_iter().enumerate() {
                let mode = if preset.unsigned { "Unsigned" } else { "Signed" };
                let folder_label = if preset.folder.is_empty() {
                    "Root".to_owned()
                } else {
                    preset.folder.clone()
                };
                let subtitle = format!("{mode}  •  Folder: {folder_label}");
                let url_del = parsed_url.clone();
                let cloud_del = cloud_name.clone();
                let preset_name = preset.name.clone();
                list_rows.push(card(
                    Icon::FileExt,
                    preset.name,
                    Some(Cow::Owned(subtitle)),
                    Button::new(("preset-del", ix), "Delete")
                        .in_row()
                        .key_stop()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            let Some(remotes) = this
                                .workspace
                                .upgrade()
                                .map(|ws| std::sync::Arc::clone(&ws.read(cx).services.remotes))
                            else {
                                return;
                            };
                            let url_d = url_del.clone();
                            let cloud_d = cloud_del.clone();
                            let pname = preset_name.clone();
                            let (tx, rx) = flume::bounded(1);
                            crate::platform::spawn_thread("cloudinary-del-preset", move || {
                                let _ = tx.send(remotes.delete_cloudinary_preset(&url_d, &pname));
                            });
                            cx.spawn(async move |panel, cx| {
                                if let Ok(res) = rx.recv_async().await {
                                    let _ = panel.update(cx, |panel, cx| {
                                        match res {
                                            Ok(()) => {
                                                panel.cloudinary_presets.borrow_mut().remove(&cloud_d);
                                                *panel.preset_status.borrow_mut() =
                                                    Some("Preset deleted".to_owned());
                                            }
                                            Err(e) => {
                                                *panel.preset_status.borrow_mut() =
                                                    Some(format!("Error: {e}"));
                                            }
                                        }
                                        cx.notify();
                                    });
                                }
                            })
                            .detach();
                        }))
                        .into_any_element(),
                ));
            }
        }
    }

    div()
        .flex()
        .flex_col()
        .gap(theme::s_8())
        .child(create_row)
        .children(list_rows)
        .into_any_element()
}
