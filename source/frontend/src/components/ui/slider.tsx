export function Slider({ value, min, max, step = 0.05, onChange, "aria-label": label, className = "" }: {
  value: number;
  min: number;
  max: number;
  step?: number;
  onChange: (value: number) => void;
  "aria-label"?: string;
  className?: string;
}) {
  const span = max > min ? max - min : 1;
  const pct = Math.min(100, Math.max(0, ((value - min) / span) * 100));

  return (
    <span className={`host-slider ${className}`}>
      <input
        type="range"
        aria-label={label}
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(event) => onChange(Number(event.currentTarget.value))}
      />
      <span className="host-slider-track" aria-hidden="true">
        <span className="host-slider-fill" style={{ width: `${pct}%` }} />
      </span>
      <span className="host-slider-thumb" style={{ left: `${pct}%` }} aria-hidden="true" />
    </span>
  );
}
