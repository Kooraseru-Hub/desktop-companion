import * as SelectPrimitive from "@radix-ui/react-select";
import { Check, ChevronDown, ChevronUp } from "lucide-react";
import { cn } from "@/lib/utils";

export function Select<Value extends string>({ label, value, onChange, options, className, disabled }: {
  label: string;
  value: Value;
  onChange: (value: Value) => void;
  options: readonly { value: Value; label: string }[];
  className?: string;
  disabled?: boolean;
}) {
  return (
    <SelectPrimitive.Root value={value} disabled={disabled} onValueChange={(next) => {
      const option = options.find(({ value }) => value === next);
      if (option) onChange(option.value);
    }}>
      <SelectPrimitive.Trigger
        aria-label={label}
        className={cn(
          "flex min-h-8 min-w-0 items-center justify-between gap-2 rounded-sm border border-border bg-button px-2 text-start text-sm text-button-text focus-visible:outline-2 focus-visible:outline-ring data-[state=open]:border-ring disabled:opacity-50",
          className,
        )}
      >
        <span className="truncate"><SelectPrimitive.Value /></span>
        <SelectPrimitive.Icon asChild>
          <ChevronDown size={14} aria-hidden="true" className="shrink-0" />
        </SelectPrimitive.Icon>
      </SelectPrimitive.Trigger>
      <SelectPrimitive.Portal>
        <SelectPrimitive.Content
          position="popper"
          align="start"
          sideOffset={3}
          collisionPadding={6}
          className="z-50 max-h-(--radix-select-content-available-height) w-(--radix-select-trigger-width) overflow-hidden rounded-sm border border-border bg-button text-sm text-button-text shadow-md"
        >
          <SelectPrimitive.ScrollUpButton className="grid h-5 place-items-center">
            <ChevronUp size={14} aria-hidden="true" />
          </SelectPrimitive.ScrollUpButton>
          <SelectPrimitive.Viewport className="p-0.5">
            {options.map(({ value, label }) => (
              <SelectPrimitive.Item
                key={value}
                value={value}
                className="relative flex min-h-7 cursor-default items-center rounded-xs py-1 ps-2 pe-7 outline-none data-highlighted:bg-selection data-highlighted:text-selection-text"
              >
                <SelectPrimitive.ItemText>{label}</SelectPrimitive.ItemText>
                <SelectPrimitive.ItemIndicator className="absolute end-2">
                  <Check size={14} aria-hidden="true" />
                </SelectPrimitive.ItemIndicator>
              </SelectPrimitive.Item>
            ))}
          </SelectPrimitive.Viewport>
          <SelectPrimitive.ScrollDownButton className="grid h-5 place-items-center">
            <ChevronDown size={14} aria-hidden="true" />
          </SelectPrimitive.ScrollDownButton>
        </SelectPrimitive.Content>
      </SelectPrimitive.Portal>
    </SelectPrimitive.Root>
  );
}
