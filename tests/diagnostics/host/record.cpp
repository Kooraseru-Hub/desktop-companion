// Record the isolated compositor's output, independently of Desktop Companion.
#include "screencast-client.h"
#include <wayland-client.h>
#include <gst/gst.h>
#include <gst/app/gstappsink.h>
#include <gst/video/video.h>
#include <algorithm>
#include <chrono>
#include <cstring>
#include <fstream>
#include <iostream>
#include <string>

namespace {
struct Output {
    wl_output *output = nullptr;
    zkde_screencast_unstable_v1 *screencast = nullptr;
    uint32_t node = 0;
    bool failed = false;
};
}

int main(int argc, char **argv)
{
    if (argc != 4)
        return 2;
    const int maxFrames = std::stoi(argv[3]);
    if (maxFrames < 1 || maxFrames > 90)
        return 2;
    gst_init(nullptr, nullptr);
    auto *display = wl_display_connect(nullptr);
    if (!display)
        return 1;
    Output output;
    const wl_registry_listener registry{
        [](void *data, wl_registry *registry, uint32_t id, const char *name, uint32_t version) {
            auto &output = *static_cast<Output *>(data);
            if (!std::strcmp(name, wl_output_interface.name) && !output.output)
                output.output = static_cast<wl_output *>(wl_registry_bind(registry, id, &wl_output_interface, 1));
            if (!std::strcmp(name, zkde_screencast_unstable_v1_interface.name))
                output.screencast = static_cast<zkde_screencast_unstable_v1 *>(
                    wl_registry_bind(registry, id, &zkde_screencast_unstable_v1_interface, std::min(version, 5u)));
        },
        [](void *, wl_registry *, uint32_t) {},
    };
    wl_registry_add_listener(wl_display_get_registry(display), &registry, &output);
    if (wl_display_roundtrip(display) < 0 || !output.output || !output.screencast) {
        std::cerr << "Isolated KWin did not advertise output screencast\n";
        return 1;
    }
    auto *stream = zkde_screencast_unstable_v1_stream_output(
        output.screencast, output.output, ZKDE_SCREENCAST_UNSTABLE_V1_POINTER_HIDDEN);
    const zkde_screencast_stream_unstable_v1_listener listener{
        [](void *data, zkde_screencast_stream_unstable_v1 *) { static_cast<Output *>(data)->failed = true; },
        [](void *data, zkde_screencast_stream_unstable_v1 *, uint32_t node) { static_cast<Output *>(data)->node = node; },
        [](void *data, zkde_screencast_stream_unstable_v1 *, const char *error) {
            std::cerr << error << '\n';
            static_cast<Output *>(data)->failed = true;
        },
        nullptr,
    };
    zkde_screencast_stream_unstable_v1_add_listener(stream, &listener, &output);
    while (!output.node && !output.failed && wl_display_dispatch(display) >= 0) {}
    if (!output.node)
        return 1;

    std::string pipelineName = "pipewiresrc path=" + std::to_string(output.node) +
        " ! videoconvert ! video/x-raw,format=RGB ! appsink name=recorder sync=false max-buffers=6";
    GError *error = nullptr;
    GstElement *pipeline = gst_parse_launch(pipelineName.c_str(), &error);
    if (error || !pipeline) {
        if (error) std::cerr << error->message << '\n';
        return 1;
    }
    auto *sink = gst_bin_get_by_name(GST_BIN(pipeline), "recorder");
    std::ofstream pixels(argv[1], std::ios::binary);
    std::ofstream meta(argv[2]);
    gst_element_set_state(pipeline, GST_STATE_PLAYING);
    int recorded = 0;
    GstClockTime last = GST_CLOCK_TIME_NONE;
    while (recorded < maxFrames) {
        auto *sample = gst_app_sink_try_pull_sample(GST_APP_SINK(sink), 3 * GST_SECOND);
        if (!sample)
            break;
        auto *buffer = gst_sample_get_buffer(sample);
        const GstClockTime pts = GST_BUFFER_PTS(buffer);
        if (GST_CLOCK_TIME_IS_VALID(last) && GST_CLOCK_TIME_IS_VALID(pts) && pts >= last && pts - last < GST_SECOND / 31) {
            gst_sample_unref(sample);
            continue;
        }
        GstVideoInfo info;
        GstVideoFrame frame;
        if (!gst_video_info_from_caps(&info, gst_sample_get_caps(sample)) ||
            info.width > 1280 || info.height > 720 ||
            !gst_video_frame_map(&frame, &info, buffer, GST_MAP_READ)) {
            gst_sample_unref(sample);
            break;
        }
        const auto received = std::chrono::duration_cast<std::chrono::microseconds>(
            std::chrono::system_clock::now().time_since_epoch()).count();
        const char *image = static_cast<char *>(GST_VIDEO_FRAME_PLANE_DATA(&frame, 0));
        for (unsigned row = 0; row < info.height; row++)
            pixels.write(image + row * GST_VIDEO_FRAME_PLANE_STRIDE(&frame, 0), info.width * 3);
        meta << recorded++ << ' ' << pts << ' ' << received << ' ' << info.width << ' ' << info.height << std::endl;
        last = pts;
        gst_video_frame_unmap(&frame);
        gst_sample_unref(sample);
    }
    gst_element_set_state(pipeline, GST_STATE_NULL);
    gst_object_unref(sink);
    gst_object_unref(pipeline);
    zkde_screencast_stream_unstable_v1_close(stream);
    wl_display_flush(display);
    wl_display_disconnect(display);
    if (recorded != maxFrames && maxFrames == 1)
        std::cerr << "No compositor frame arrived from PipeWire\n";
    return recorded > 0 && pixels && meta ? 0 : 1;
}
