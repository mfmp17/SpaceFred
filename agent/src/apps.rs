//! Apps by bundle ID: their names and Finder icons, and the apps running now.

#![allow(unsafe_code)]

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use rune::Pixels;

/// Icons draw at this many pixels square, enough for every small icon (up to 32 pt) at 2x.
const ICON_PX: u32 = 64;

/// The Desk Switcher's top row draws icons at up to 128 pt, so its icons are rasterized
/// separately at this many pixels square (128 pt at 2x) instead of stretching [`ICON_PX`].
const LARGE_ICON_PX: u32 = 256;

#[derive(Clone)]
pub struct App {
    pub name: String,
    /// `None` when the app isn't installed here; the view draws its initial.
    pub icon: Option<Pixels>,
}

/// Process-wide cache of looked-up app names and rasterized icons shared across
/// Settings, HUD, Window Overlay, and Desk Switcher so each bundle ID is only
/// queried and rasterized once on the main thread.
#[derive(Clone, Default)]
pub struct SharedCatalog(Arc<Mutex<HashMap<String, App>>>);

#[derive(Default)]
pub struct Catalog {
    apps: HashMap<String, App>,
    /// [`LARGE_ICON_PX`] icons, looked up only for the surfaces that draw them that big.
    large: HashMap<String, Option<Pixels>>,
    /// Display names cached without rasterizing a small [`ICON_PX`] icon first.
    names: HashMap<String, String>,
    shared: SharedCatalog,
}

impl Catalog {
    #[must_use]
    pub fn with_shared(shared: SharedCatalog) -> Self {
        Self {
            apps: HashMap::new(),
            large: HashMap::new(),
            names: HashMap::new(),
            shared,
        }
    }

    /// The app with `bundle_id`, looked up once across all surfaces sharing this catalog.
    pub fn get(&mut self, bundle_id: &str) -> App {
        if let Some(app) = self.apps.get(bundle_id) {
            return app.clone();
        }
        if let Ok(guard) = self.shared.0.lock()
            && let Some(app) = guard.get(bundle_id)
        {
            let app = app.clone();
            self.apps.insert(bundle_id.to_owned(), app.clone());
            return app;
        }
        let app = lookup(bundle_id);
        if let Ok(mut guard) = self.shared.0.lock() {
            guard.insert(bundle_id.to_owned(), app.clone());
        }
        self.apps.insert(bundle_id.to_owned(), app.clone());
        app
    }

    /// Already looked up, for the view (which can't look anything up).
    pub fn cached(&self, bundle_id: &str) -> Option<&App> {
        self.apps.get(bundle_id)
    }

    /// Icons (for the apps installed here) and names for `bundle_ids`, each looked up once,
    /// for an overlay's view, which can't look anything up.
    pub fn icons_and_names<'a>(
        &mut self,
        bundle_ids: impl IntoIterator<Item = &'a String>,
    ) -> (HashMap<String, Pixels>, HashMap<String, String>) {
        let mut icons = HashMap::new();
        let mut names = HashMap::new();
        for bundle_id in bundle_ids {
            if !names.contains_key(bundle_id) {
                let app = self.get(bundle_id);
                names.insert(bundle_id.clone(), app.name);
                if let Some(pixels) = app.icon {
                    icons.insert(bundle_id.clone(), pixels);
                }
            }
        }
        (icons, names)
    }

    /// 256 px icons for the installed apps among `bundle_ids`, each rasterized once, for views
    /// that draw icons bigger than the 64 px ones cover at 2x.
    pub fn large_icons<'a>(
        &mut self,
        bundle_ids: impl IntoIterator<Item = &'a String>,
    ) -> HashMap<String, Pixels> {
        let mut icons = HashMap::new();
        for bundle_id in bundle_ids {
            let icon = self
                .large
                .entry(bundle_id.clone())
                .or_insert_with(|| lookup_icon(bundle_id, LARGE_ICON_PX));
            if let Some(pixels) = icon {
                icons.insert(bundle_id.clone(), pixels.clone());
            }
        }
        icons
    }

    /// 256 px icons and display names for `bundle_ids`, avoiding redundant 64 px icon rasterization
    /// when a surface only renders large icons (such as Ghost Slots).
    pub fn large_icons_and_names<'a>(
        &mut self,
        bundle_ids: impl IntoIterator<Item = &'a String>,
    ) -> (HashMap<String, Pixels>, HashMap<String, String>) {
        let mut icons = HashMap::new();
        let mut names = HashMap::new();
        for bundle_id in bundle_ids {
            if names.contains_key(bundle_id) {
                continue;
            }
            let cached_name = self
                .names
                .get(bundle_id)
                .cloned()
                .or_else(|| self.apps.get(bundle_id).map(|app| app.name.clone()))
                .or_else(|| {
                    self.shared
                        .0
                        .lock()
                        .ok()
                        .and_then(|guard| guard.get(bundle_id).map(|app| app.name.clone()))
                });
            let cached_large = self.large.get(bundle_id).cloned();
            let (name, large_icon) = match (cached_name, cached_large) {
                (Some(name), Some(icon)) => (name, icon),
                (Some(name), None) => {
                    let icon = lookup_icon(bundle_id, LARGE_ICON_PX);
                    self.large.insert(bundle_id.clone(), icon.clone());
                    (name, icon)
                }
                (None, Some(icon)) => {
                    let name = lookup_name(bundle_id);
                    self.names.insert(bundle_id.clone(), name.clone());
                    (name, icon)
                }
                (None, None) => {
                    let app = lookup_at(bundle_id, LARGE_ICON_PX);
                    self.names.insert(bundle_id.clone(), app.name.clone());
                    self.large.insert(bundle_id.clone(), app.icon.clone());
                    (app.name, app.icon)
                }
            };
            names.insert(bundle_id.clone(), name);
            if let Some(pixels) = large_icon {
                icons.insert(bundle_id.clone(), pixels);
            }
        }
        (icons, names)
    }

    pub fn insert(&mut self, bundle_id: &str, app: App) {
        if let Ok(mut guard) = self.shared.0.lock() {
            guard.insert(bundle_id.to_owned(), app.clone());
        }
        self.apps.insert(bundle_id.to_owned(), app);
    }
}

/// A running app with a Dock icon.
#[derive(Clone)]
pub struct Running {
    pub bundle_id: String,
    pub name: String,
}

#[cfg(target_os = "macos")]
pub fn running() -> Vec<Running> {
    use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};
    objc2::rc::autoreleasepool(|_| {
        let apps = NSWorkspace::sharedWorkspace().runningApplications();
        let mut running: Vec<Running> = apps
            .iter()
            .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
            .filter_map(|app| {
                Some(Running {
                    bundle_id: app.bundleIdentifier()?.to_string(),
                    name: app.localizedName()?.to_string(),
                })
            })
            .filter(|app| {
                app.bundle_id != "one.frederico.spacefred" && app.bundle_id != "anomaly.spaceman"
            })
            .collect();
        running.sort_by_key(|app| app.name.to_lowercase());
        running.dedup_by(|a, b| a.bundle_id == b.bundle_id);
        running
    })
}

#[cfg(not(target_os = "macos"))]
pub fn running() -> Vec<Running> {
    Vec::new()
}

/// The apps a fixture has running, so a still's Add menu doesn't list this Mac's.
pub fn fixture_running() -> Vec<Running> {
    [
        ("com.anthropic.claudefordesktop", "Claude"),
        ("com.apple.Notes", "Notes"),
        ("com.apple.Safari", "Safari"),
        ("com.tinyspeck.slackmacgap", "Slack"),
        ("com.apple.Stickies", "Stickies"),
    ]
    .map(|(bundle_id, name)| Running {
        bundle_id: bundle_id.to_owned(),
        name: name.to_owned(),
    })
    .into()
}

const KNOWN_WINDOW_MANAGERS: &[(&str, &str)] = &[
    ("bobko.aerospace", "AeroSpace"),
    ("com.amethyst.Amethyst", "Amethyst"),
    ("com.knollsoft.Rectangle", "Rectangle"),
    ("com.knollsoft.Hookshot", "Rectangle Pro"),
    ("com.crowdcafe.windowmagnet", "Magnet"),
    ("com.hegenberg.BetterSnapTool", "BetterSnapTool"),
    ("com.KaiMrgn.Loop", "Loop"),
    ("co.soffes.Swish", "Swish"),
    ("com.highlyopinionated.swish", "Swish"),
];

pub fn window_manager_name(
    bundle_id: Option<&str>,
    executable: Option<&str>,
) -> Option<&'static str> {
    if let Some(bundle_id) = bundle_id {
        for &(known_id, name) in KNOWN_WINDOW_MANAGERS {
            if bundle_id.eq_ignore_ascii_case(known_id) {
                return Some(name);
            }
        }
    }
    if executable.is_some_and(|name| name.eq_ignore_ascii_case("yabai")) {
        return Some("yabai");
    }
    None
}

/// Other macOS window managers currently running alongside Spaceman.
#[cfg(target_os = "macos")]
pub fn conflicting_window_managers() -> Vec<String> {
    use objc2_app_kit::NSWorkspace;
    objc2::rc::autoreleasepool(|_| {
        let apps = NSWorkspace::sharedWorkspace().runningApplications();
        let mut names: Vec<String> = apps
            .iter()
            .filter_map(|app| {
                let bundle_id = app.bundleIdentifier().map(|id| id.to_string());
                let executable = app
                    .executableURL()
                    .and_then(|url| url.lastPathComponent())
                    .map(|name| name.to_string());
                window_manager_name(bundle_id.as_deref(), executable.as_deref()).map(str::to_owned)
            })
            .collect();
        names.sort();
        names.dedup();
        names
    })
}

#[cfg(not(target_os = "macos"))]
pub fn conflicting_window_managers() -> Vec<String> {
    Vec::new()
}

/// Asks the running window manager called `name` to quit. Returns whether one was asked.
#[cfg(target_os = "macos")]
pub fn quit_window_manager(name: &str) -> bool {
    use objc2_app_kit::NSWorkspace;
    objc2::rc::autoreleasepool(|_| {
        NSWorkspace::sharedWorkspace()
            .runningApplications()
            .iter()
            .filter(|app| {
                let bundle_id = app.bundleIdentifier().map(|id| id.to_string());
                let executable = app
                    .executableURL()
                    .and_then(|url| url.lastPathComponent())
                    .map(|name| name.to_string());
                window_manager_name(bundle_id.as_deref(), executable.as_deref()) == Some(name)
            })
            // Every match is asked, so no short-circuit.
            .filter(|app| app.terminate())
            .count()
            > 0
    })
}

/// The app's `LSApplicationCategoryType` from its `Info.plist`, such as
/// `public.app-category.developer-tools`. `None` when it isn't installed or declares none.
#[cfg(target_os = "macos")]
pub fn category(bundle_id: &str) -> Option<String> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSBundle, NSString};
    objc2::rc::autoreleasepool(|_| {
        let url = NSWorkspace::sharedWorkspace()
            .URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle_id))?;
        let value = NSBundle::bundleWithURL(&url)?
            .objectForInfoDictionaryKey(&NSString::from_str("LSApplicationCategoryType"))?;
        let category = value.downcast::<NSString>().ok()?.to_string();
        (!category.is_empty()).then_some(category)
    })
}

#[cfg(not(target_os = "macos"))]
pub fn category(_: &str) -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
fn lookup(bundle_id: &str) -> App {
    lookup_at(bundle_id, ICON_PX)
}

#[cfg(target_os = "macos")]
fn lookup_at(bundle_id: &str, px: u32) -> App {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSFileManager, NSString};
    objc2::rc::autoreleasepool(|_| {
        let workspace = NSWorkspace::sharedWorkspace();
        let Some(path) = workspace
            .URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle_id))
            .and_then(|url| url.path())
        else {
            return App {
                name: fallback_name(bundle_id),
                icon: None,
            };
        };
        let name = NSFileManager::defaultManager()
            .displayNameAtPath(&path)
            .to_string();
        let name = name.strip_suffix(".app").unwrap_or(&name).to_owned();
        let icon = raster::fitted(&workspace.iconForFile(&path), px).map(|(w, h, rgba)| {
            let pixels = Pixels::new();
            pixels.set(w, h, rgba);
            pixels
        });
        App { name, icon }
    })
}

#[cfg(target_os = "macos")]
fn lookup_name(bundle_id: &str) -> String {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSFileManager, NSString};
    objc2::rc::autoreleasepool(|_| {
        let Some(path) = NSWorkspace::sharedWorkspace()
            .URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle_id))
            .and_then(|url| url.path())
        else {
            return fallback_name(bundle_id);
        };
        let name = NSFileManager::defaultManager()
            .displayNameAtPath(&path)
            .to_string();
        name.strip_suffix(".app").unwrap_or(&name).to_owned()
    })
}

/// The installed app's icon drawn `px` pixels square, `None` when it isn't installed here.
#[cfg(target_os = "macos")]
fn lookup_icon(bundle_id: &str, px: u32) -> Option<Pixels> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::NSString;
    objc2::rc::autoreleasepool(|_| {
        let workspace = NSWorkspace::sharedWorkspace();
        let path = workspace
            .URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle_id))?
            .path()?;
        let (w, h, rgba) = raster::fitted(&workspace.iconForFile(&path), px)?;
        let pixels = Pixels::new();
        pixels.set(w, h, rgba);
        Some(pixels)
    })
}

#[cfg(not(target_os = "macos"))]
fn lookup_icon(_: &str, _: u32) -> Option<Pixels> {
    None
}

#[cfg(not(target_os = "macos"))]
fn lookup(bundle_id: &str) -> App {
    lookup_at(bundle_id, ICON_PX)
}

#[cfg(not(target_os = "macos"))]
fn lookup_at(bundle_id: &str, _: u32) -> App {
    App {
        name: fallback_name(bundle_id),
        icon: None,
    }
}

#[cfg(not(target_os = "macos"))]
fn lookup_name(bundle_id: &str) -> String {
    fallback_name(bundle_id)
}

/// `com.tinyspeck.slackmacgap` → `Slackmacgap`: the last part of the ID, for apps not installed.
pub fn fallback_name(bundle_id: &str) -> String {
    let last = bundle_id.rsplit('.').next().unwrap_or(bundle_id);
    let mut chars = last.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

#[cfg(target_os = "macos")]
mod raster {
    use objc2::{AllocAnyThread, rc::Retained};
    use objc2_app_kit::{
        NSBitmapImageRep, NSCompositingOperation, NSDeviceRGBColorSpace, NSGraphicsContext, NSImage,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    /// `image` drawn into a `px` square as straight-alpha RGBA.
    pub fn fitted(image: &NSImage, px: u32) -> Option<(u32, u32, Vec<u8>)> {
        let edge = f64::from(px);
        let bitmap = draw(px as isize, || {
            image.drawInRect_fromRect_operation_fraction(
                NSRect::new(NSPoint::new(0., 0.), NSSize::new(edge, edge)),
                NSRect::ZERO,
                NSCompositingOperation::SourceOver,
                1.0,
            );
        })?;
        let stride = usize::try_from(bitmap.bytesPerRow()).ok()?;
        let row = px as usize * 4;
        let data = bitmap.bitmapData();
        if data.is_null() || stride < row {
            return None;
        }
        // SAFETY: AppKit owns `px` rows of `stride` bytes while `bitmap` lives.
        let bytes = unsafe { std::slice::from_raw_parts(data, stride * px as usize) };
        let mut out = Vec::with_capacity(row * px as usize);
        for line in bytes.chunks_exact(stride) {
            out.extend_from_slice(&line[..row]);
        }
        // The bitmap is premultiplied. Headless SSH sessions without an active iconservices
        // cache can yield an all-transparent buffer; return None so views draw their fallback.
        let mut any_visible = false;
        for pixel in out.as_chunks_mut::<4>().0 {
            let alpha = u16::from(pixel[3]);
            if alpha > 0 {
                any_visible = true;
            }
            if alpha > 0 && alpha < 255 {
                for channel in &mut pixel[..3] {
                    *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
        any_visible.then_some((px, px, out))
    }

    fn draw(edge: isize, paint: impl FnOnce()) -> Option<Retained<NSBitmapImageRep>> {
        struct Restore;
        impl Drop for Restore {
            fn drop(&mut self) {
                NSGraphicsContext::restoreGraphicsState_class();
            }
        }
        // SAFETY: Null planes ask AppKit to allocate a packed RGBA buffer it owns.
        let bitmap = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                edge,
                edge,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                0,
                0,
            )
        }?;
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)?;
        NSGraphicsContext::saveGraphicsState_class();
        let restore = Restore;
        NSGraphicsContext::setCurrentContext(Some(&context));
        paint();
        context.flushGraphics();
        drop(restore);
        Some(bitmap)
    }
}
