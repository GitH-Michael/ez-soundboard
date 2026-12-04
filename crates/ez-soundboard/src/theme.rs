//! The colour theme: dark, light, or the desktop's own setting.
//!
//! winit reports no system theme on Linux, so the desktop's setting is read from the XDG
//! desktop portal (`org.freedesktop.appearance` `color-scheme`) on a thread of its own: once
//! at start, then on each `SettingChanged` signal, waking the window only when it changes.
//! No portal (or no answer) leaves it dark, with nothing shown. On Windows winit reports
//! the system's setting itself, and that is what System follows there.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use eframe::egui;
use ezsb_core::ThemeChoice;
#[cfg(target_os = "linux")]
use futures_lite::StreamExt;
#[cfg(target_os = "linux")]
use zbus::zvariant::{OwnedValue, Value};

use crate::App;

#[cfg(target_os = "linux")]
const NAMESPACE: &str = "org.freedesktop.appearance";
#[cfg(target_os = "linux")]
const KEY: &str = "color-scheme";
/// The portal's "no preference", also what is known before (or without) an answer.
#[cfg(target_os = "linux")]
const NO_PREFERENCE: u8 = 0;

/// The desktop's light or dark setting as the portal last said it. Without a listener
/// (tests, `App::default`) it is "no preference".
#[derive(Clone, Default)]
pub(crate) struct SystemTheme(Arc<AtomicU8>);

impl SystemTheme {
    /// Starts reading the portal on a thread of its own; `ctx` is woken when the setting
    /// changes. Never blocks the caller.
    #[cfg(target_os = "linux")]
    pub fn listen(ctx: egui::Context) -> SystemTheme {
        let theme = SystemTheme::default();
        if !session_bus_exists() {
            // A failed connection would leave zbus's helper threads behind for nothing.
            return theme;
        }
        let shared = theme.0.clone();
        let spawned = std::thread::Builder::new()
            .name("theme-portal".into())
            .spawn(move || {
                // Any failure (no session bus, no portal, an old portal): stays dark.
                let _ = watch_portal(&shared, &ctx);
            });
        drop(spawned);
        theme
    }

    /// No portal to read: the window asks winit (see [`App::apply_theme`]).
    #[cfg(not(target_os = "linux"))]
    pub fn listen(_ctx: egui::Context) -> SystemTheme {
        SystemTheme::default()
    }

    /// The desktop's theme, if it has a preference.
    pub fn get(&self) -> Option<egui::Theme> {
        theme_of_scheme(u32::from(self.0.load(Ordering::Relaxed)))
    }
}

/// The portal's `color-scheme` (0: no preference, 1: dark, 2: light) as a theme.
pub(crate) fn theme_of_scheme(scheme: u32) -> Option<egui::Theme> {
    match scheme {
        1 => Some(egui::Theme::Dark),
        2 => Some(egui::Theme::Light),
        _ => None,
    }
}

/// The number in a portal answer. `ReadOne` gives it as is, the older `Read` wraps it in
/// one more variant.
#[cfg(target_os = "linux")]
pub(crate) fn scheme_of(value: &Value<'_>) -> Option<u32> {
    match value {
        Value::U32(n) => Some(*n),
        Value::Value(inner) => scheme_of(inner),
        _ => None,
    }
}

/// The theme to show for `choice`: System takes the desktop's, and dark when it has none.
pub(crate) fn resolve(choice: ThemeChoice, system: Option<egui::Theme>) -> egui::Theme {
    match choice {
        ThemeChoice::Dark => egui::Theme::Dark,
        ThemeChoice::Light => egui::Theme::Light,
        ThemeChoice::System => system.unwrap_or(egui::Theme::Dark),
    }
}

#[cfg(target_os = "linux")]
fn store(shared: &AtomicU8, ctx: &egui::Context, value: &Value<'_>) {
    let Some(scheme) = scheme_of(value) else {
        return;
    };
    let scheme = u8::try_from(scheme).unwrap_or(NO_PREFERENCE);
    if shared.swap(scheme, Ordering::Relaxed) != scheme {
        ctx.request_repaint();
    }
}

/// Whether the desktop has a session bus where zbus would look for one: its address in
/// the environment, or the usual socket in the runtime folder.
#[cfg(target_os = "linux")]
fn session_bus_exists() -> bool {
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
        || std::env::var_os("XDG_RUNTIME_DIR")
            .is_some_and(|dir| std::path::Path::new(&dir).join("bus").exists())
}

/// Reads the setting, then waits for its changes (blocked, not polling) until the bus goes.
/// The connection's own work runs here too, so zbus starts no thread of its own.
#[cfg(target_os = "linux")]
fn watch_portal(shared: &AtomicU8, ctx: &egui::Context) -> zbus::Result<()> {
    async_io::block_on(async {
        let bus = zbus::connection::Builder::session()?
            .internal_executor(false)
            .build()
            .await?;
        let drive = async {
            loop {
                bus.executor().tick().await;
            }
        };
        futures_lite::future::or(follow(&bus, shared, ctx), drive).await
    })
}

/// [`watch_portal`]'s reading and listening. A desktop with no portal (or one without the
/// setting) ends it: there is nothing to follow, and it stays dark.
#[cfg(target_os = "linux")]
async fn follow(
    bus: &zbus::Connection,
    shared: &AtomicU8,
    ctx: &egui::Context,
) -> zbus::Result<()> {
    let portal = zbus::proxy::Builder::<zbus::Proxy<'_>>::new(bus)
        .destination("org.freedesktop.portal.Desktop")?
        .path("/org/freedesktop/portal/desktop")?
        .interface("org.freedesktop.portal.Settings")?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;
    // Listen first, so a change between the read and the listening is not missed.
    let mut changes = portal.receive_signal("SettingChanged").await?;
    let read = match portal
        .call::<_, _, OwnedValue>("ReadOne", &(NAMESPACE, KEY))
        .await
    {
        Ok(value) => value,
        Err(_) => portal.call("Read", &(NAMESPACE, KEY)).await?,
    };
    store(shared, ctx, &read);
    while let Some(message) = changes.next().await {
        let body = message.body();
        let Ok((namespace, key, value)) = body.deserialize::<(String, String, Value<'_>)>() else {
            continue;
        };
        if namespace == NAMESPACE && key == KEY {
            store(shared, ctx, &value);
        }
    }
    Ok(())
}

impl App {
    /// Shows the desktop's light or dark setting when the theme is System.
    pub(crate) fn set_system_theme(&mut self, system: SystemTheme) {
        self.system_theme = system;
    }

    /// Puts the chosen theme on `ctx` if it isn't there yet (and only then: nothing
    /// changes, nothing repaints).
    pub(crate) fn apply_theme(&self, ctx: &egui::Context) {
        let system = self.system_theme.get();
        #[cfg(not(target_os = "linux"))]
        let system = system.or_else(|| ctx.system_theme());
        let wanted = resolve(self.settings.theme, system);
        if ctx.theme() != wanted {
            ctx.set_theme(wanted);
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_portal_scheme_maps_to_a_theme() {
        assert_eq!(theme_of_scheme(0), None);
        assert_eq!(theme_of_scheme(1), Some(egui::Theme::Dark));
        assert_eq!(theme_of_scheme(2), Some(egui::Theme::Light));
        assert_eq!(theme_of_scheme(3), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_scheme_is_read_from_both_answer_shapes() {
        assert_eq!(scheme_of(&Value::U32(2)), Some(2));
        let wrapped = Value::Value(Box::new(Value::U32(1)));
        assert_eq!(scheme_of(&wrapped), Some(1));
        assert_eq!(scheme_of(&Value::from("dark")), None);
    }

    #[test]
    fn system_follows_the_desktop_and_is_dark_without_one() {
        use egui::Theme::{Dark, Light};
        assert_eq!(resolve(ThemeChoice::System, None), Dark);
        assert_eq!(resolve(ThemeChoice::System, Some(Light)), Light);
        assert_eq!(resolve(ThemeChoice::Dark, Some(Light)), Dark);
        assert_eq!(resolve(ThemeChoice::Light, Some(Dark)), Light);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_stored_answer_is_what_the_listener_reports() {
        let theme = SystemTheme::default();
        assert_eq!(theme.get(), None);
        store(&theme.0, &egui::Context::default(), &Value::U32(2));
        assert_eq!(theme.get(), Some(egui::Theme::Light));
        store(&theme.0, &egui::Context::default(), &Value::from("x"));
        assert_eq!(theme.get(), Some(egui::Theme::Light));
    }
}
