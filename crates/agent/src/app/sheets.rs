//! The confirmation sheet (Acknowledge with an optional note,
//! `alarm-lifecycle.md`) and the Settings window.

use super::{with_app, App};
use crate::net::{Cmd, Status};
use crate::platform::Kind;
use crate::settings;
use crate::ui::{self, SettingsWindow, Sheet};
use crate::{fmt, signin, token};
use lockdown_protocol::{AgentAlarm, TokenResponse};
use slint::{CloseRequestResponse, ComponentHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Default)]
pub struct Sheets {
    sheet: Option<(i64, Sheet)>,
    settings: Option<SettingsWindow>,
    /// While waiting for the browser: set to cancel that sign-in.
    signing_in: Option<Arc<AtomicBool>>,
    sign_in_error: Option<String>,
}

impl Sheets {
    pub fn sheet_for(&self) -> Option<i64> {
        self.sheet.as_ref().map(|s| s.0)
    }

    /// A second Stream Deck press confirms the open sheet.
    /// A second Stream Deck press: acknowledges, or closes the sheet if
    /// this person already has.
    pub fn confirm_open_sheet(&mut self) {
        match &self.sheet {
            Some((_, s)) if !s.get_acked() => s.invoke_confirm(s.get_note()),
            Some(_) => self.close_sheet(),
            None => {}
        }
    }

    pub fn close_sheet(&mut self) {
        if let Some((_, s)) = self.sheet.take() {
            let _ = s.hide();
        }
    }

    /// Keeps open windows in step with the alarm list and the connection.
    pub fn refresh(&mut self, alarms: &[AgentAlarm], status: &str, signed_in: bool) {
        if let Some((id, sheet)) = &self.sheet {
            match alarms.iter().find(|a| a.id == *id) {
                Some(a) => fill_sheet(sheet, a),
                // Resolved: nothing left to acknowledge.
                None => self.close_sheet(),
            }
        }
        if let Some(w) = &self.settings {
            w.set_signed_in(signed_in);
            w.set_busy(self.signing_in.is_some());
            let waiting = self.signing_in.is_some().then(|| {
                "Waiting for the browser: sign in there and confirm this computer.".to_string()
            });
            let line = waiting.or_else(|| self.sign_in_error.clone());
            w.set_status(line.unwrap_or_else(|| status.to_string()).into());
        }
    }
}

fn fill_sheet(sheet: &Sheet, a: &AgentAlarm) {
    sheet.set_heading(a.title.clone().into());
    sheet.set_level(a.level.number() as i32);
    sheet.set_level_name(a.level.to_string().to_uppercase().into());
    let mut detail = format!("Since {}", fmt::clock(a.fired_at));
    if a.is_drill {
        detail.push_str(" · DRILL");
    }
    sheet.set_detail(detail.into());
    sheet.set_acked(a.acked_by_me);
}

impl App {
    pub fn open_sheet(&mut self, id: i64) {
        let Some(a) = self.alarm(id).cloned() else {
            return;
        };
        if self.sheets.sheet_for() != Some(id) {
            self.sheets.close_sheet();
            let sheet = Sheet::new().expect("sheet window");
            sheet.on_confirm(move |note| {
                let note = note.to_string();
                with_app(move |app| match app.ack(id, note) {
                    Ok(()) => {
                        app.sheets.close_sheet();
                        app.changed();
                    }
                    Err(e) => {
                        if let Some((_, s)) = &app.sheets.sheet {
                            s.set_error(e.into());
                        }
                    }
                })
            });
            sheet.on_cancel(|| {
                with_app(|app| {
                    app.sheets.close_sheet();
                    app.changed();
                })
            });
            sheet.on_open_hub(move || with_app(move |app| app.open_hub(&format!("/alarms/{id}"))));
            sheet.window().on_close_requested(|| {
                with_app(|app| {
                    app.sheets.sheet = None;
                    app.changed();
                });
                CloseRequestResponse::HideWindow
            });
            fill_sheet(&sheet, &a);
            ui::show(&sheet, Kind::Sheet, self.centered(440.0, 330.0));
            self.sheets.sheet = Some((id, sheet));
        }
        self.changed();
    }

    pub fn open_settings(&mut self) {
        if self.sheets.settings.is_some() {
            return;
        }
        let w = SettingsWindow::new().expect("settings window");
        w.set_hub_url(self.settings.hub_url.clone().into());
        w.set_toast_level2(self.settings.toast_level2);
        w.set_toast_level3(self.settings.toast_level3);
        w.set_frame_level4(self.settings.frame_level4);
        w.set_start_at_sign_in(crate::startup::enabled());
        w.on_sign_in(|hub| {
            let hub = settings::normalize_hub(&hub);
            with_app(move |app| app.sign_in(hub))
        });
        w.on_sign_out(|| with_app(|app| app.sign_out()));
        w.on_save(|| with_app(|app| app.save_settings()));
        w.on_close_it(|| with_app(|app| app.close_settings()));
        w.window().on_close_requested(|| {
            with_app(|app| app.sheets.settings = None);
            CloseRequestResponse::HideWindow
        });
        ui::show(&w, Kind::Sheet, self.centered(460.0, 440.0));
        self.sheets.settings = Some(w);
        self.changed();
    }

    fn close_settings(&mut self) {
        if let Some(w) = self.sheets.settings.take() {
            let _ = w.hide();
        }
    }

    fn save_settings(&mut self) {
        let Some(w) = &self.sheets.settings else {
            return;
        };
        let hub = settings::normalize_hub(&w.get_hub_url());
        let moved = hub != self.settings.hub_url;
        self.settings.hub_url = hub.clone();
        self.settings.toast_level2 = w.get_toast_level2();
        self.settings.toast_level3 = w.get_toast_level3();
        self.settings.frame_level4 = w.get_frame_level4();
        if let Err(e) = self.settings.save() {
            self.sheets.sign_in_error = Some(format!("Couldn't save: {e:#}"));
        }
        if moved {
            let t = self.token.clone().map(|t| (hub, t));
            let _ = self.net.send(Cmd::Connect(t));
        }
        let start = w.get_start_at_sign_in();
        if start != crate::startup::enabled() {
            if let Err(e) = crate::startup::set(start) {
                // Stay open so the person sees why.
                self.sheets.sign_in_error =
                    Some(format!("Couldn't change starting at sign-in: {e:#}"));
                self.changed();
                return;
            }
        }
        self.close_settings();
        self.changed();
    }

    /// Opens the hub's link page in the browser and waits for it in the
    /// background. Pressing Sign in again (say the tab was closed) drops
    /// the old attempt and opens the page afresh.
    fn sign_in(&mut self, hub: String) {
        if url::Url::parse(&hub).is_err() {
            self.sheets.sign_in_error = Some(
                "Type the hub's address first, e.g. http://lockdown.example.ts.net:8080".into(),
            );
            self.changed();
            return;
        }
        if let Some(old) = self.sheets.signing_in.take() {
            old.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.sheets.signing_in = Some(cancel.clone());
        self.sheets.sign_in_error = None;
        self.settings.hub_url = hub.clone();
        let _ = self.settings.save();
        std::thread::spawn(move || {
            let r = signin::sign_in(&hub, &cancel).map_err(|e| format!("{e:#}"));
            let _ = slint::invoke_from_event_loop(move || {
                with_app(move |app| app.signed_in(hub, &cancel, r))
            });
        });
        self.changed();
    }

    fn signed_in(
        &mut self,
        hub: String,
        attempt: &Arc<AtomicBool>,
        r: Result<TokenResponse, String>,
    ) {
        // A newer attempt replaced this one.
        if !self
            .sheets
            .signing_in
            .as_ref()
            .is_some_and(|a| Arc::ptr_eq(a, attempt))
        {
            return;
        }
        self.sheets.signing_in = None;
        match r.and_then(|t| {
            token::save(&t.token)
                .map(|_| t)
                .map_err(|e| format!("{e:#}"))
        }) {
            Ok(t) => {
                self.token = Some(t.token.clone());
                self.settings.device_id = Some(t.device_id);
                let _ = self.settings.save();
                let _ = self.net.send(Cmd::Connect(Some((hub, t.token))));
                self.status = Status::Connecting;
                // Back from the browser: show that it worked.
                if let Some(w) = &self.sheets.settings {
                    crate::ui::with_os_window(w, |w| crate::platform::decorate(w, Kind::Sheet));
                }
            }
            Err(e) => self.sheets.sign_in_error = Some(e),
        }
        self.changed();
    }

    /// Forgets the token here. Revoking it on the hub is in the hub page's
    /// Settings › Desktop computers.
    fn sign_out(&mut self) {
        token::forget();
        self.token = None;
        self.settings.device_id = None;
        let _ = self.settings.save();
        let _ = self.net.send(Cmd::Connect(None));
        self.me = None;
        self.changed();
    }
}
