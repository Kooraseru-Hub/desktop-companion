//! Compositor-synchronized transparent XDG toplevel used while a character is
//! seated on a desktop window so KWin moves the surface atomically with the window.

use super::{cursor::Cursor, present::Presenter};
use anyhow::Result;
use smithay_client_toolkit::{
    compositor::{CompositorState, Region},
    shell::{
        WaylandSurface,
        xdg::{
            XdgShell,
            window::{Window, WindowDecorations},
        },
    },
};
use wayland_client::{Connection, QueueHandle, protocol::wl_surface};

/// Owns a borderless, transparent XDG toplevel whose position is synchronized
/// directly by KWin when attached to a tracked desktop window.
pub(super) struct AttachedSurface {
    pub(super) window: Window,
    pub(super) presenter: Presenter,
    pub(super) app_id: String,
    pub(super) configured: bool,
    pub(super) size: (u32, u32),
    pub(super) scale: u32,
    pub(super) active: bool,
    pub(super) presented: bool,
    pub(super) anchor_window_id: Option<String>,
    /// Target window's top-left (x, y) at the moment we anchored surface-local coordinates.
    pub(super) anchor_window_origin: Option<(f32, f32)>,
    /// Last offset sent to companion-cursor so we don't spam stdin unnecessarily.
    last_sent: Option<(bool, String, i32, i32)>,
    /// Monotonic sequence number for the most recent attachment command sent to KWin.
    pub(super) attachment_seq: u64,
}

impl AttachedSurface {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn create<D>(
        app: &bevy::prelude::App,
        connection: Connection,
        compositor: &CompositorState,
        xdg_shell: &XdgShell,
        qh: &QueueHandle<D>,
        app_id: String,
        size: (u32, u32),
        scale: u32,
    ) -> Result<Self>
    where
        D: smithay_client_toolkit::compositor::CompositorHandler
            + smithay_client_toolkit::shell::xdg::window::WindowHandler
            + wayland_client::Dispatch<wl_surface::WlSurface, smithay_client_toolkit::compositor::SurfaceData>
            + wayland_client::Dispatch<smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_surface::XdgSurface, smithay_client_toolkit::shell::xdg::window::WindowData>
            + wayland_client::Dispatch<smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_toplevel::XdgToplevel, smithay_client_toolkit::shell::xdg::window::WindowData>
            + wayland_client::Dispatch<smithay_client_toolkit::reexports::protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, smithay_client_toolkit::shell::xdg::window::WindowData>
            + 'static,
    {
        let wl_surface = compositor.create_surface(qh);
        let window = xdg_shell.create_window(wl_surface, WindowDecorations::None, qh);
        window.set_title("Desktop Companion");
        window.set_app_id(app_id.clone());
        let w = size.0.max(1);
        let h = size.1.max(1);
        window.set_min_size(Some((w, h)));
        window.set_max_size(Some((w, h)));
        // Start with an empty input region so the surface is click-through until populated.
        if let Ok(empty) = Region::new(compositor) {
            window
                .wl_surface()
                .set_input_region(Some(empty.wl_region()));
        }
        window.commit();
        let presenter = Presenter::from_app_xdg(app, connection, window.clone())?;
        Ok(Self {
            window,
            presenter,
            app_id,
            configured: false,
            size: (w, h),
            scale: scale.max(1),
            active: false,
            presented: false,
            anchor_window_id: None,
            anchor_window_origin: None,
            last_sent: None,
            attachment_seq: 0,
        })
    }

    pub(super) fn surface(&self) -> &wl_surface::WlSurface {
        self.window.wl_surface()
    }

    pub(super) fn on_configure(&mut self, size: (u32, u32), scale: u32) -> Result<()> {
        let w = size.0.max(1);
        let h = size.1.max(1);
        self.size = (w, h);
        self.scale = scale.max(1);
        self.presenter.configure(w * self.scale, h * self.scale)?;
        self.configured = true;
        Ok(())
    }

    /// Returns true once companion-cursor has acknowledged positioning for the current attachment.
    pub(super) fn is_positioned(&self, acked_seq: u64) -> bool {
        self.active && self.attachment_seq > 0 && acked_seq >= self.attachment_seq
    }

    /// Commits a transparent frame so KWin maps the XDG toplevel into `workspace.windowList()`
    /// before we hand off visible rendering from the layer-shell surface.
    pub(super) fn ensure_mapped(
        &mut self,
        compositor: &CompositorState,
        source_view: Option<bevy::render::render_resource::TextureView>,
    ) {
        if !self.configured || self.presented {
            return;
        }
        let phys_w = (self.size.0 * self.scale) as f32;
        let phys_h = (self.size.1 * self.scale) as f32;
        if matches!(
            self.presenter.draw_view(
                source_view,
                [0.0, 0.0, phys_w, phys_h],
                false,
                &[],
                0.0,
                || {
                    if let Ok(empty) = Region::new(compositor) {
                        self.window
                            .wl_surface()
                            .set_input_region(Some(empty.wl_region()));
                    }
                },
            ),
            Ok(true)
        ) {
            self.presented = true;
        }
    }

    /// Computes or reuses the fixed anchor for `window_id` and updates KWin's attachment offset.
    pub(super) fn sync_attachment(
        &mut self,
        cursor: Option<&mut Cursor>,
        window_id: &str,
        window_origin: (f32, f32),
        output_origin: (i32, i32),
    ) -> (f32, f32) {
        if self.anchor_window_id.as_deref() != Some(window_id) {
            self.anchor_window_id = Some(window_id.to_owned());
            self.anchor_window_origin = Some(window_origin);
        }
        let anchor = self.anchor_window_origin.unwrap_or(window_origin);
        let offset_x = output_origin.0 - anchor.0.round() as i32;
        let offset_y = output_origin.1 - anchor.1.round() as i32;
        let key = (true, window_id.to_owned(), offset_x, offset_y);
        if self.last_sent.as_ref() != Some(&key)
            && let Some(cursor) = cursor
        {
            let next_seq = self.attachment_seq.wrapping_add(1);
            if cursor
                .set_window_attachment_seq(
                    true,
                    &self.app_id,
                    Some(window_id),
                    None,
                    offset_x,
                    offset_y,
                    next_seq,
                )
                .is_ok()
            {
                self.attachment_seq = next_seq;
                self.last_sent = Some(key);
            }
        }
        self.active = true;
        anchor
    }

    /// Clears KWin attachment and hides the overlay surface.
    pub(super) fn detach(
        &mut self,
        cursor: Option<&mut Cursor>,
        compositor: &CompositorState,
        source_view: Option<bevy::render::render_resource::TextureView>,
    ) {
        let key = (false, String::new(), 0, 0);
        if self.last_sent.as_ref() != Some(&key)
            && let Some(cursor) = cursor
        {
            let next_seq = self.attachment_seq.wrapping_add(1);
            if cursor
                .set_window_attachment_seq(false, &self.app_id, None, None, 0, 0, next_seq)
                .is_ok()
            {
                self.attachment_seq = next_seq;
                self.last_sent = None;
            }
        }
        if self.presented && self.configured {
            let phys_w = (self.size.0 * self.scale) as f32;
            let phys_h = (self.size.1 * self.scale) as f32;
            let _ = self.presenter.draw_view(
                source_view,
                [0.0, 0.0, phys_w, phys_h],
                false,
                &[],
                0.0,
                || {
                    if let Ok(empty) = Region::new(compositor) {
                        self.window
                            .wl_surface()
                            .set_input_region(Some(empty.wl_region()));
                    }
                },
            );
            self.presented = false;
        }
        self.active = false;
        self.anchor_window_id = None;
        self.anchor_window_origin = None;
    }

    /// Delta between the target window's current position and its anchor origin.
    pub(super) fn window_delta(&self, current_window_origin: (f32, f32)) -> (f32, f32) {
        let anchor = self.anchor_window_origin.unwrap_or(current_window_origin);
        (
            current_window_origin.0 - anchor.0,
            current_window_origin.1 - anchor.1,
        )
    }
}
