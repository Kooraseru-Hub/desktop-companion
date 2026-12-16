import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { ManagementClient, WanderArea } from "./client";
import { managementClient, type RuntimeManagementSnapshot } from "./management";

const { client, animationDirectory } = managementClient((request) =>
  invoke<RuntimeManagementSnapshot>("management_request", { request }),
);

export const tauriClient: ManagementClient = {
  ...client,
  takeDestination: () => invoke<string | null>("management_destination"),
  watchDesktop: async (onDestination, onRefresh) => {
    const stopDestination = await listen("management-destination", onDestination);
    try {
      const stopRefresh = await listen("management-refresh", onRefresh);
      return () => { stopDestination(); stopRefresh(); };
    } catch (error) {
      stopDestination();
      throw error;
    }
  },
  pickWanderArea: /Linux/.test(navigator.userAgent) ? () => invoke<WanderArea | null>("pick_wander_area") : undefined,
  pickMotionFiles: (provider, title) => open({
    title,
    multiple: true,
    defaultPath: animationDirectory(),
    filters: [{ name: provider.name, extensions: provider.extensions }],
  }),
  pickAsset: (provider, title) => open({
    title,
    filters: [{ name: provider.name, extensions: provider.extensions }],
  }),
  pickAudioFile: () => open({
    title: "Select dance audio",
    filters: [{ name: "Audio", extensions: ["wav", "mp3", "ogg", "flac"] }],
  }),
};
