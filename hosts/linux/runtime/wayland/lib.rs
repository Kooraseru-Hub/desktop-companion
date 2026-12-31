//! Own the Wayland resources for as long as wgpu can access their FFI handles.
#![cfg(target_os = "linux")]
use anyhow::{Context, Result};
use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle,
};
use smithay_client_toolkit::shell::{
    WaylandSurface, wlr_layer::LayerSurface, xdg::window::Window,
};
use std::ptr::NonNull;
use wayland_client::{Connection, Proxy};

fn create_wayland_surface(
    instance: &wgpu::Instance,
    connection: &Connection,
    wl_surface: &wayland_client::protocol::wl_surface::WlSurface,
    label: &str,
) -> Result<wgpu::Surface<'static>> {
    let display =
        NonNull::new(connection.backend().display_ptr().cast()).context("null wl_display")?;
    let window = NonNull::new(wl_surface.id().as_ptr().cast()).context("null wl_surface")?;
    // SAFETY: `system` selects real libwayland pointers. The caller retains
    // the connection and shell surface owner until AFTER the wgpu surface drops.
    // No native destroy operation or mutable access is exposed by this API.
    unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(RawDisplayHandle::Wayland(WaylandDisplayHandle::new(
                display,
            ))),
            raw_window_handle: RawWindowHandle::Wayland(WaylandWindowHandle::new(window)),
        })
    }
    .with_context(|| format!("create GPU surface for {label}"))
}

/// Fields drop in declaration order: GPU surface, layer role, then connection.
/// The native objects are private and never transferred out of this owner.
pub struct LayerGpuSurface {
    surface: wgpu::Surface<'static>,
    _layer: LayerSurface,
    _connection: Connection,
}

impl LayerGpuSurface {
    /// Creates a GPU surface while retaining the native owners behind its raw handles.
    ///
    /// # Errors
    /// Reports unavailable native handles or GPU surface creation failure.
    pub fn new(
        instance: &wgpu::Instance,
        connection: Connection,
        layer: LayerSurface,
    ) -> Result<Self> {
        let surface = create_wayland_surface(
            instance,
            &connection,
            layer.wl_surface(),
            "layer-shell",
        )?;
        Ok(Self {
            surface,
            _layer: layer,
            _connection: connection,
        })
    }

    /// Borrows the GPU surface whose native connection and layer remain owned by this wrapper.
    pub fn surface(&self) -> &wgpu::Surface<'static> {
        &self.surface
    }
}

/// Fields drop in declaration order: GPU surface, XDG window role, then connection.
/// Used by the isolated experimental compositor-managed attachment prototype.
pub struct XdgGpuSurface {
    surface: wgpu::Surface<'static>,
    _window: Window,
    _connection: Connection,
}

impl XdgGpuSurface {
    /// Creates a GPU surface backed by an XDG toplevel while retaining its native owners.
    ///
    /// # Errors
    /// Reports unavailable native handles or GPU surface creation failure.
    pub fn new(
        instance: &wgpu::Instance,
        connection: Connection,
        window: Window,
    ) -> Result<Self> {
        let surface = create_wayland_surface(
            instance,
            &connection,
            window.wl_surface(),
            "xdg-toplevel",
        )?;
        Ok(Self {
            surface,
            _window: window,
            _connection: connection,
        })
    }

    /// Borrows the GPU surface whose native connection and XDG window remain owned by this wrapper.
    pub fn surface(&self) -> &wgpu::Surface<'static> {
        &self.surface
    }
}
