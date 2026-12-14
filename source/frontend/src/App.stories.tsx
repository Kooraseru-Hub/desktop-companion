import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { App } from "./App";
import { createMockClient } from "./runtime/mock";

const meta = {
  title: "Desktop Companion/Application",
  component: App,
  args: { client: createMockClient() },
  argTypes: { client: { control: false } },
  decorators: [(Story) => (
    <div className="panel-preview border border-border">
      <Story />
    </div>
  )],
} satisfies Meta<typeof App>;

export default meta;
type Story = StoryObj<typeof meta>;

export const EmptyRoster: Story = {};
export const FirstRunSetup: Story = {
  args: { client: createMockClient(undefined, null) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const language = await canvas.findByRole("combobox", { name: "Interface language" });
    await expect(language).toHaveTextContent("System default (English fallback)");
    language.focus();
    await userEvent.keyboard("[Space]");
    const menu = within(canvasElement.ownerDocument.body);
    await waitFor(() => expect(menu.getByRole("option", { name: /System default/ })).toHaveFocus());
    await userEvent.keyboard("[ArrowDown]");
    await waitFor(() => expect(menu.getByRole("option", { name: /^English$/ })).toHaveFocus());
    await userEvent.keyboard("[Enter]");
    await expect(language).toHaveTextContent("English");
    await waitFor(() => expect(language).toHaveFocus());
  },
};
export const CharacterSetup: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "Setup New Character" }));
    await expect(canvas.getByRole("textbox", { name: "Name" })).toBeVisible();
    await expect(canvas.getByLabelText("Character model")).toBeVisible();
  },
};
export const CharacterWorkflow: Story = {
  args: { client: createMockClient() },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "Setup New Character" }));
    const add = canvas.getByRole("button", { name: "Add Character" });
    await expect(add).toBeDisabled();
    await userEvent.type(canvas.getByRole("textbox", { name: "Name" }), "Mochi");
    await userEvent.click(add);

    const enabled = await canvas.findByRole("switch", { name: "Enable Mochi" });
    await expect(enabled).toBeChecked();
    await userEvent.click(enabled);
    await expect(enabled).not.toBeChecked();

    await userEvent.click(canvas.getByRole("button", { name: "Mochi" }));
    await userEvent.click(canvas.getByRole("button", { name: "Behavior" }));
    const lookTransition = canvas.getByRole("spinbutton", { name: "Look transition (s)" });
    await expect(lookTransition).toBeDisabled();
    const followCursor = canvas.getByRole("switch", { name: "Look toward cursor" });
    followCursor.focus();
    await userEvent.keyboard("[Space]");
    await expect(lookTransition).toBeEnabled();

    const movement = canvas.getByRole("combobox", { name: "Travel pattern" });
    await userEvent.click(movement);
    const menu = within(canvasElement.ownerDocument.body);
    await userEvent.click(await menu.findByRole("option", { name: "Stay still" }));
    await expect(canvas.queryByRole("spinbutton", { name: "Travel speed (px/s)" })).not.toBeInTheDocument();
    await userEvent.click(movement);
    await userEvent.click(await menu.findByRole("option", { name: "Wander" }));
    await expect(canvas.getByRole("spinbutton", { name: "Travel speed (px/s)" })).toBeVisible();

    await userEvent.click(canvas.getByRole("button", { name: "Back to character settings" }));
    await userEvent.click(canvas.getByRole("button", { name: "Animations" }));
    await userEvent.click(canvas.getByRole("combobox", { name: "Animation category" }));
    await userEvent.click(await menu.findByRole("option", { name: "Movement" }));
    const walk = canvas.getByLabelText(/Add movement clip/);
    await userEvent.upload(walk, new File(["motion fixture"], "test-walk.vrma"));
    await expect(await canvas.findByText("test-walk")).toBeVisible();
    await userEvent.click(canvas.getByRole("button", { name: "Remove test-walk" }));
    await waitFor(() => expect(canvas.queryByText("test-walk")).not.toBeInTheDocument());

    await userEvent.click(canvas.getByRole("button", { name: "Back to character settings" }));
    await userEvent.click(canvas.getByRole("button", { name: "Rig & IK" }));
    await userEvent.click(canvas.getByRole("button", { name: "Back to character settings" }));
    await userEvent.click(canvas.getByRole("button", { name: "Debug" }));
    await userEvent.click(canvas.getByRole("switch", { name: "Gaze target and direction" }));
    await expect(canvas.getByText(/Cyan: head direction/)).toBeVisible();
    await userEvent.click(canvas.getByRole("button", { name: "Back to character settings" }));
    await userEvent.click(canvas.getByRole("button", { name: "Character details" }));

    const name = canvas.getByRole("textbox", { name: "Name" });
    await userEvent.clear(name);
    await userEvent.type(name, "Miso");
    await userEvent.click(canvas.getByRole("button", { name: "Save Changes" }));
    await expect(canvas.getByRole("heading", { name: "Miso" })).toBeVisible();
    await userEvent.click(canvas.getByRole("button", { name: "Behavior" }));
    await expect(canvas.getByRole("switch", { name: "Look toward cursor" })).toBeChecked();
    await userEvent.click(canvas.getByRole("button", { name: "Back to character settings" }));
    await userEvent.click(canvas.getByRole("button", { name: "Debug" }));
    await expect(canvas.getByRole("switch", { name: "Gaze target and direction" })).toBeChecked();
    await userEvent.click(canvas.getByRole("button", { name: "Back to character settings" }));
    await userEvent.click(canvas.getByRole("button", { name: "Character details" }));

    await userEvent.click(canvas.getByRole("button", { name: "Remove Character" }));
    await userEvent.click(canvas.getByRole("button", { name: "Cancel" }));
    await expect(canvas.getByRole("textbox", { name: "Name" })).toHaveValue("Miso");
    await userEvent.click(canvas.getByRole("button", { name: "Remove Character" }));
    await userEvent.click(canvas.getByRole("button", { name: /^Remove$/ }));
    await expect(canvas.getByRole("heading", { name: "No companions yet" })).toBeVisible();
  },
};
export const MamboSettings: Story = {
  args: { client: createMockClient({
    companions: [{ id: "mambo", name: "Mambo" }],
    runtime: { status: "mock" },
  }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "Mambo" }));
    await expect(canvas.getByRole("button", { name: "Behavior" })).toBeVisible();
    await expect(canvas.getByRole("button", { name: "Animations" })).toBeVisible();
  },
};

export const ScrollableRoster: Story = {
  args: {
    client: createMockClient({
      companions: [
        "Mochi", "Pepper", "Button", "Maple", "Miso", "Clover",
        "Juniper", "Pip", "Sprout", "Poppy", "Fern", "Biscuit",
      ].map((name) => ({ id: name, name })),
      runtime: { status: "mock" },
    }),
  },
};
export const RuntimeUnavailable: Story = {
  args: { client: createMockClient({ companions: [], runtime: { status: "unavailable" } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(canvas.getByRole("button", { name: "Settings" }));
    await expect(canvas.getByText("Runtime unavailable")).toBeVisible();
  },
};
