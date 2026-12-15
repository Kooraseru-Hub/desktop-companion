export function Switch({ checked, onCheckedChange, "aria-label": label }: {
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
  "aria-label"?: string;
}) {
  return (
    <span className="host-switch">
      <input
        type="checkbox"
        role="switch"
        aria-label={label}
        checked={checked}
        onChange={(event) => onCheckedChange(event.currentTarget.checked)}
      />
      <span className="host-switch-track" aria-hidden="true" />
    </span>
  );
}
