import { useId } from "react";

interface ChoiceProps {
  label: string;
  value: string;
  options: (readonly [value: string, label: string])[];
  disabled: boolean;
  onChange: (value: string) => void;
}

export function Choice({ label, value, options, disabled, onChange }: ChoiceProps) {
  const id = useId();
  return (
    <div className="grid min-h-10 grid-cols-[10rem_1fr] items-center gap-4">
      <label htmlFor={id} className="text-secondary">
        {label}
      </label>
      <select
        id={id}
        className="field w-44"
        value={value}
        disabled={disabled}
        onChange={(event) => onChange(event.target.value)}
      >
        {options.map(([option, text]) => (
          <option key={option} value={option}>
            {text}
          </option>
        ))}
      </select>
    </div>
  );
}

export function SaveError({ error }: { error: string | undefined }) {
  if (!error) return null;
  return (
    <p role="alert" className="text-critical">
      {error}
    </p>
  );
}
