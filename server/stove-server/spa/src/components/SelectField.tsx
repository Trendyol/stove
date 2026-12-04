import { Combobox } from "@base-ui/react/combobox";
import { useId } from "react";
import { Icon } from "./Icon";

export interface SelectOption {
  value: string;
  label: string;
  disabled?: boolean;
}

interface SelectFieldProps {
  label: string;
  labelTitle?: string;
  hideLabel?: boolean;
  wrapperClassName?: string;
  value: string;
  options: readonly SelectOption[];
  disabled?: boolean;
  placeholder?: string;
  onOpen?: () => void;
  onChange: (value: string) => void;
}

export function SelectField({
  label,
  labelTitle,
  hideLabel,
  wrapperClassName,
  value,
  options,
  disabled,
  placeholder,
  onOpen,
  onChange,
}: SelectFieldProps) {
  const id = useId();
  const selected = options.find((option) => option.value === value) ?? null;
  return (
    <Combobox.Root
      items={options}
      value={selected}
      isItemEqualToValue={(a, b) => a.value === b.value}
      onValueChange={(option) => {
        if (option) onChange(option.value);
      }}
      onOpenChange={(open) => {
        if (open) onOpen?.();
      }}
      disabled={disabled}
      autoHighlight
      modal={false}
    >
      <label htmlFor={id} className={wrapperClassName}>
        <span className={hideLabel ? "sr-only" : undefined} title={labelTitle}>
          {label}
        </span>
        <span className="stove-choice">
          <Combobox.Input
            id={id}
            placeholder={placeholder ?? "Type to filter…"}
            autoComplete="off"
            spellCheck={false}
            onKeyDown={(event) => {
              if (
                event.key.length === 1 &&
                !event.ctrlKey &&
                !event.metaKey &&
                event.currentTarget.getAttribute("aria-expanded") === "false"
              )
                event.currentTarget.select();
            }}
            onClick={(event) => {
              if (event.currentTarget.value === selected?.label) event.currentTarget.select();
            }}
            onFocus={(event) => event.currentTarget.select()}
          />
          <Icon name="chevron" className="stove-choice-caret" />
        </span>
      </label>
      <Combobox.Portal>
        <Combobox.Positioner className="stove-choice-position" sideOffset={4}>
          <Combobox.Popup className="stove-choice-menu">
            <Combobox.Empty className="stove-choice-empty">No matching options</Combobox.Empty>
            <Combobox.List aria-label={label}>
              {(option: SelectOption) => (
                <Combobox.Item key={option.value} value={option} disabled={option.disabled}>
                  {option.label}
                  <Combobox.ItemIndicator aria-hidden="true">✓</Combobox.ItemIndicator>
                </Combobox.Item>
              )}
            </Combobox.List>
          </Combobox.Popup>
        </Combobox.Positioner>
      </Combobox.Portal>
    </Combobox.Root>
  );
}
