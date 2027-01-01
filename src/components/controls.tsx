import { useEffect, useId, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import { Chevron } from "./icons";

interface Option<T> {
  value: T;
  label: string;
  disabled?: boolean;
}

export function Toggle({ on, onChange, label, disabled }: { on: boolean; onChange: (on: boolean) => void; label: string; disabled?: boolean }) {
  return <button type="button" role="switch" className="toggle" aria-checked={on} aria-label={label} disabled={disabled} onClick={() => onChange(!on)} />;
}

/** A radio group drawn as a row of buttons. Arrow keys move the choice. */
export function Segmented<T extends string | number>(props: { label: string; value: T; options: Option<T>[]; onChange: (value: T) => void; disabled?: boolean }) {
  const { label, value, options, onChange, disabled } = props;
  const group = useRef<HTMLDivElement>(null);
  const move = (event: KeyboardEvent) => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    const usable = options.filter((o) => !o.disabled);
    const next = usable[(usable.findIndex((o) => o.value === value) + step + usable.length) % usable.length];
    onChange(next.value);
    group.current?.querySelectorAll("button")[options.indexOf(next)]?.focus();
  };
  return (
    <div className="segmented" role="radiogroup" aria-label={label} ref={group} onKeyDown={move}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          aria-checked={option.value === value}
          tabIndex={option.value === value ? 0 : -1}
          disabled={disabled || option.disabled}
          onClick={() => onChange(option.value)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

export function Slider(props: { label: string; value: number; min: number; max: number; step: number; onChange: (value: number) => void; disabled?: boolean }) {
  const { label, value, min, max, step, onChange, disabled } = props;
  const style = { "--fill": `${((value - min) / (max - min)) * 100}%` } as CSSProperties;
  return <input type="range" className="slider" aria-label={label} {...{ value, min, max, step, disabled, style }} onChange={(event) => onChange(Number(event.target.value))} />;
}

/** A themed dropdown with the keyboard behavior of a native one. */
export function Select<T extends string>(props: { label: string; value: T; options: Option<T>[]; onChange: (value: T) => void; disabled?: boolean }) {
  const { label, value, options, onChange, disabled } = props;
  const id = useId();
  const root = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [up, setUp] = useState(false);
  const [active, setActive] = useState(0);
  const current = Math.max(0, options.findIndex((o) => o.value === value));

  useEffect(() => {
    if (!open) return;
    const close = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    window.addEventListener("pointerdown", close);
    return () => window.removeEventListener("pointerdown", close);
  }, [open]);

  const show = () => {
    const box = root.current!.getBoundingClientRect();
    setUp(window.innerHeight - box.bottom < Math.min(options.length * 36 + 24, 260));
    setActive(current);
    setOpen(true);
  };
  const pick = (index: number) => {
    onChange(options[index].value);
    setOpen(false);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (["ArrowDown", "ArrowUp", "Enter", " ", "Escape", "Home", "End"].includes(event.key)) event.preventDefault();
    else return;
    if (!open) {
      if (event.key !== "Escape") show();
      return;
    }
    event.stopPropagation();
    if (event.key === "ArrowDown") setActive((i) => Math.min(i + 1, options.length - 1));
    if (event.key === "ArrowUp") setActive((i) => Math.max(i - 1, 0));
    if (event.key === "Home") setActive(0);
    if (event.key === "End") setActive(options.length - 1);
    if (event.key === "Escape") setOpen(false);
    if (event.key === "Enter" || event.key === " ") pick(active);
  };

  return (
    <div className="select" ref={root}>
      <button
        type="button"
        role="combobox"
        aria-label={label}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={`${id}-list`}
        aria-activedescendant={open ? `${id}-${active}` : undefined}
        disabled={disabled}
        onClick={() => (open ? setOpen(false) : show())}
        onKeyDown={onKeyDown}
        onBlur={() => setOpen(false)}
      >
        <span className="clip-text">{options[current]?.label}</span>
        <Chevron />
      </button>
      {open && (
        <ul id={`${id}-list`} role="listbox" aria-label={label} className={up ? "up" : undefined}>
          {options.map((option, i) => (
            <li
              key={option.value}
              id={`${id}-${i}`}
              role="option"
              aria-selected={i === current}
              className={i === active ? "active" : undefined}
              onPointerMove={() => setActive(i)}
              onPointerDown={(event) => {
                event.preventDefault();
                pick(i);
              }}
            >
              {option.label}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** Text box that commits on Enter or blur and puts the old value back when the new one is wrong. */
export function CommitField(props: { label: string; value: string; onCommit: (text: string) => boolean; className?: string; disabled?: boolean }) {
  const { label, value, onCommit, className = "field", disabled } = props;
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    if (draft !== null && draft !== value) onCommit(draft);
    setDraft(null);
  };
  return (
    <input
      className={className}
      aria-label={label}
      value={draft ?? value}
      disabled={disabled}
      spellCheck={false}
      onChange={(event) => setDraft(event.target.value)}
      onFocus={(event) => event.target.select()}
      onBlur={commit}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.key === "Enter") event.currentTarget.blur();
        if (event.key === "Escape") {
          setDraft(null);
          requestAnimationFrame(() => (event.target as HTMLInputElement).blur());
        }
      }}
    />
  );
}
