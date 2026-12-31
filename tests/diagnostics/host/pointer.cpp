#include "fake-input-client.h"
#include <linux/input-event-codes.h>
#include <wayland-client.h>
#include <chrono>
#include <cstring>
#include <iostream>
#include <sstream>
#include <string>
#include <thread>

int main()
{
    wl_display *display = wl_display_connect(nullptr);
    if (!display)
        return 1;
    org_kde_kwin_fake_input *pointer = nullptr;
    const wl_registry_listener listener{
        [](void *data, wl_registry *registry, uint32_t id, const char *interface, uint32_t version) {
            if (!std::strcmp(interface, org_kde_kwin_fake_input_interface.name) && version >= 3)
                *static_cast<org_kde_kwin_fake_input **>(data) = static_cast<org_kde_kwin_fake_input *>(
                    wl_registry_bind(registry, id, &org_kde_kwin_fake_input_interface, 3));
        },
        [](void *, wl_registry *, uint32_t) {},
    };
    wl_registry_add_listener(wl_display_get_registry(display), &listener, &pointer);
    if (wl_display_roundtrip(display) < 0 || !pointer) {
        std::cerr << "Isolated compositor did not advertise native test input\n";
        return 1;
    }
    org_kde_kwin_fake_input_authenticate(pointer, "Desktop Companion diagnostics", "Isolated window-following acceptance");
    std::string line;
    while (std::getline(std::cin, line)) {
        std::istringstream input(line);
        std::string action;
        input >> action;
        int x, y;
        if (action == "move" && input >> x >> y) {
            org_kde_kwin_fake_input_pointer_motion_absolute(pointer, wl_fixed_from_int(x), wl_fixed_from_int(y));
        } else if (action == "down" || action == "up") {
            org_kde_kwin_fake_input_button(pointer, BTN_LEFT, action == "down");
        } else if (action == "wait" && input >> x && x >= 0 && x <= 1000) {
            std::this_thread::sleep_for(std::chrono::milliseconds(x));
            continue;
        } else {
            return 2;
        }
        if (wl_display_roundtrip(display) < 0)
            return 1;
        auto timestamp = std::chrono::system_clock::now().time_since_epoch();
        std::cout << std::chrono::duration_cast<std::chrono::microseconds>(timestamp).count()
                  << ' ' << line << std::endl;
    }
    wl_display_disconnect(display);
}
