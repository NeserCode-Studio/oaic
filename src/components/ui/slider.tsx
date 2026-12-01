import * as React from "react";
import * as SliderPrimitive from "@radix-ui/react-slider";

import { cn } from "@/lib/utils";

type SliderStyle = React.CSSProperties & {
  "--slider-progress"?: number;
  "--slider-progress-position"?: string;
  "--slider-buffered-progress"?: number;
};

interface SliderProps extends React.ComponentProps<
  typeof SliderPrimitive.Root
> {
  bufferedValue?: number;
  loading?: boolean;
  transformProgress?: boolean;
}

function Slider({
  className,
  defaultValue,
  value,
  min = 0,
  max = 100,
  bufferedValue,
  loading = false,
  style,
  transformProgress = false,
  ...props
}: SliderProps) {
  const _values = React.useMemo(
    () =>
      Array.isArray(value)
        ? value
        : Array.isArray(defaultValue)
          ? defaultValue
          : [min, max],
    [value, defaultValue, min, max]
  );
  const currentValue = _values[0] ?? min;
  const valueRange = max - min;
  const currentPercent =
    valueRange > 0
      ? Math.min(100, Math.max(0, ((currentValue - min) / valueRange) * 100))
      : 0;
  const bufferedPercent =
    bufferedValue === undefined || valueRange <= 0
      ? 0
      : Math.min(
          100,
          Math.max(currentPercent, ((bufferedValue - min) / valueRange) * 100)
        );
  const resolvedStyle = transformProgress
    ? ({
        ...style,
        "--slider-progress": currentPercent / 100,
        "--slider-progress-position": `${currentPercent}%`,
        "--slider-buffered-progress": bufferedPercent / 100,
      } as SliderStyle)
    : style;

  return (
    <SliderPrimitive.Root
      data-slot="slider"
      data-loading={loading ? "" : undefined}
      data-transform-progress={transformProgress ? "" : undefined}
      defaultValue={defaultValue}
      value={value}
      min={min}
      max={max}
      aria-busy={loading || undefined}
      style={resolvedStyle}
      className={cn(
        "relative flex w-full touch-none items-center select-none data-[disabled]:opacity-50 data-[orientation=vertical]:h-full data-[orientation=vertical]:min-h-44 data-[orientation=vertical]:w-auto data-[orientation=vertical]:flex-col",
        className
      )}
      {...props}
    >
      <SliderPrimitive.Track
        data-slot="slider-track"
        className={cn(
          "bg-muted relative grow overflow-hidden rounded-full data-[orientation=horizontal]:h-1.5 data-[orientation=horizontal]:w-full data-[orientation=vertical]:h-full data-[orientation=vertical]:w-1.5"
        )}
      >
        {bufferedValue !== undefined ? (
          <span
            aria-hidden="true"
            data-slot="slider-buffer"
            className="bg-muted-foreground/30 pointer-events-none absolute inset-y-0 left-0 rounded-full transition-[width] duration-150 ease-linear"
            style={
              transformProgress ? undefined : { width: `${bufferedPercent}%` }
            }
          />
        ) : null}
        <SliderPrimitive.Range
          data-slot="slider-range"
          className={cn(
            "bg-primary absolute data-[orientation=horizontal]:h-full data-[orientation=vertical]:w-full"
          )}
        />
      </SliderPrimitive.Track>
      {Array.from({ length: _values.length }, (_, index) => (
        <SliderPrimitive.Thumb
          data-slot="slider-thumb"
          key={index}
          className="border-primary bg-background ring-ring/50 relative block size-4 shrink-0 rounded-full border shadow-sm transition-[color,box-shadow] hover:ring-4 focus-visible:ring-4 focus-visible:outline-hidden disabled:pointer-events-none disabled:opacity-50"
        >
          {loading ? (
            <span
              aria-hidden="true"
              data-slot="slider-loading"
              className="slider-loading-ring"
            />
          ) : null}
        </SliderPrimitive.Thumb>
      ))}
    </SliderPrimitive.Root>
  );
}

export { Slider };
