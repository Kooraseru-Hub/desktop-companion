#include "xdg-shell-client.h"
#include <wayland-client.h>
#include <linux/input-event-codes.h>
#include <sys/mman.h>
#include <unistd.h>
#include <algorithm>
#include <cstdio>
#include <cstring>

namespace {
constexpr int width = 420;
constexpr int height = 235;
struct Window {
    wl_compositor *compositor = nullptr;
    wl_shm *shm = nullptr;
    xdg_wm_base *shell = nullptr;
    wl_surface *surface = nullptr;
    wl_buffer *pixels = nullptr;
    wl_seat *seat = nullptr;
    xdg_toplevel *toplevel = nullptr;
    bool closed = false;
};
void handleSeat(void *data, wl_seat *seat, uint32_t capabilities)
{
    if (!(capabilities & WL_SEAT_CAPABILITY_POINTER))
        return;
    static const wl_pointer_listener pointer{
        [](void *, wl_pointer *, uint32_t, wl_surface *, wl_fixed_t, wl_fixed_t) {},
        [](void *, wl_pointer *, uint32_t, wl_surface *) {},
        [](void *, wl_pointer *, uint32_t, wl_fixed_t, wl_fixed_t) {},
        [](void *data, wl_pointer *, uint32_t serial, uint32_t, uint32_t button, uint32_t state) {
            auto &window = *static_cast<Window *>(data);
            if (window.toplevel && button == BTN_LEFT && state == WL_POINTER_BUTTON_STATE_PRESSED)
                xdg_toplevel_move(window.toplevel, window.seat, serial);
        },
        [](void *, wl_pointer *, uint32_t, uint32_t, wl_fixed_t) {},
    };
    wl_pointer_add_listener(wl_seat_get_pointer(seat), &pointer, data);
}
void bind(void *data, wl_registry *registry, uint32_t id, const char *interface, uint32_t version)
{
    auto &window = *static_cast<Window *>(data);
    if (!std::strcmp(interface, wl_compositor_interface.name))
        window.compositor = static_cast<wl_compositor *>(wl_registry_bind(registry, id, &wl_compositor_interface, std::min(version, 4u)));
    if (!std::strcmp(interface, wl_shm_interface.name))
        window.shm = static_cast<wl_shm *>(wl_registry_bind(registry, id, &wl_shm_interface, 1));
    if (!std::strcmp(interface, wl_seat_interface.name) && !window.seat) {
        window.seat = static_cast<wl_seat *>(wl_registry_bind(registry, id, &wl_seat_interface, 1));
        static const wl_seat_listener listener{handleSeat, nullptr};
        wl_seat_add_listener(window.seat, &listener, &window);
    }
    if (!std::strcmp(interface, xdg_wm_base_interface.name))
        window.shell = static_cast<xdg_wm_base *>(wl_registry_bind(registry, id, &xdg_wm_base_interface, 1));
}
}

int main()
{
    wl_display *display = wl_display_connect(nullptr);
    if (!display)
        return 1;
    Window window;
    auto *registry = wl_display_get_registry(display);
    const wl_registry_listener globals{bind, [](void *, wl_registry *, uint32_t) {}};
    wl_registry_add_listener(registry, &globals, &window);
    if (wl_display_roundtrip(display) < 0 || !window.compositor || !window.shm || !window.shell)
        return 1;
    const xdg_wm_base_listener shell{[](void *, xdg_wm_base *shell, uint32_t serial) {
        xdg_wm_base_pong(shell, serial);
    }};
    xdg_wm_base_add_listener(window.shell, &shell, nullptr);
    constexpr int bytes = width * height * 4;
    int fd = memfd_create("diagnostics-fixture", MFD_CLOEXEC);
    if (fd < 0 || ftruncate(fd, bytes) != 0)
        return 1;
    void *memory = mmap(nullptr, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (memory == MAP_FAILED)
        return 1;
    std::fill_n(static_cast<uint32_t *>(memory), width * height, 0xff00f030);
    auto *pool = wl_shm_create_pool(window.shm, fd, bytes);
    window.pixels = wl_shm_pool_create_buffer(pool, 0, width, height, width * 4, WL_SHM_FORMAT_XRGB8888);
    wl_shm_pool_destroy(pool);
    close(fd);
    window.surface = wl_compositor_create_surface(window.compositor);
    auto *surface = xdg_wm_base_get_xdg_surface(window.shell, window.surface);
    const xdg_surface_listener config{[](void *data, xdg_surface *surface, uint32_t serial) {
        auto &window = *static_cast<Window *>(data);
        xdg_surface_ack_configure(surface, serial);
        wl_surface_attach(window.surface, window.pixels, 0, 0);
        wl_surface_damage(window.surface, 0, 0, width, height);
        wl_surface_commit(window.surface);
    }};
    xdg_surface_add_listener(surface, &config, &window);
    auto *toplevel = xdg_surface_get_toplevel(surface);
    window.toplevel = toplevel;
    const xdg_toplevel_listener top{
        [](void *, xdg_toplevel *, int32_t, int32_t, wl_array *) {},
        [](void *data, xdg_toplevel *) { static_cast<Window *>(data)->closed = true; },
        nullptr, nullptr,
    };
    xdg_toplevel_add_listener(toplevel, &top, &window);
    xdg_toplevel_set_title(toplevel, "Desktop Companion diagnostics fixture");
    xdg_toplevel_set_app_id(toplevel, "org.desktopcompanion.DiagnosticsFixture");
    xdg_toplevel_set_min_size(toplevel, width, height);
    xdg_toplevel_set_max_size(toplevel, width, height);
    wl_surface_commit(window.surface);
    while (!window.closed && wl_display_dispatch(display) >= 0) {}
    wl_display_disconnect(display);
    munmap(memory, bytes);
}
