import { useEffect, useRef } from "react";
import { listen } from "@tauri-apps/api/event";

import { MUSIC_EVENTS, type PlaybackSpectrumEvent } from "@/shared/music";

interface SpectrumLevels {
  bass: number;
  mid: number;
  treble: number;
}

interface SpectrumAppearance {
  colors: [string, string, string];
}

interface Ripple {
  x: number;
  y: number;
  startedAt: number;
  duration: number;
  radius: number;
  color: string;
  lineWidth: number;
  alpha: number;
}

const silent: SpectrumLevels = {
  bass: 0,
  mid: 0,
  treble: 0,
};

const MAX_RIPPLES = 48;
const RIPPLE_LINE_WIDTH = 1.05;

export function PlayerSpectrum({
  playing,
  stateVersion,
  trackKey,
}: {
  playing: boolean;
  stateVersion: number;
  trackKey: string | null;
}) {
  const surface = useRef<HTMLCanvasElement>(null);
  const stateVersionRef = useRef(stateVersion);
  const trackKeyRef = useRef(trackKey);
  const playingRef = useRef(playing);
  const levels = useRef<SpectrumLevels>({ ...silent });
  const target = useRef<SpectrumLevels>({ ...silent });
  const ripples = useRef<Ripple[]>([]);
  const startAnimation = useRef<(() => void) | null>(null);

  useEffect(() => {
    if (trackKeyRef.current !== trackKey) {
      target.current = { ...silent };
      ripples.current = [];
      startAnimation.current?.();
    }
    stateVersionRef.current = stateVersion;
    trackKeyRef.current = trackKey;
  }, [stateVersion, trackKey]);

  useEffect(() => {
    playingRef.current = playing;
    startAnimation.current?.();
  }, [playing]);

  useEffect(() => {
    const canvas = surface.current;
    const context = canvas?.getContext("2d");
    if (!canvas || !context) return;

    const reducedMotionQuery = window.matchMedia(
      "(prefers-reduced-motion: reduce)"
    );
    let reducedMotion = reducedMotionQuery.matches;
    let appearance = readAppearance(canvas);
    let width = 1;
    let height = 1;
    let pixelRatio = 1;
    let frame = 0;
    let lastFrame = performance.now();
    let spawnBudget = 0;
    let disposed = false;
    let unlisten: (() => void) | null = null;

    const resize = () => {
      const bounds = canvas.getBoundingClientRect();
      width = Math.max(1, bounds.width);
      height = Math.max(1, bounds.height);
      pixelRatio = Math.min(2, Math.max(1, window.devicePixelRatio || 1));
      canvas.width = Math.round(width * pixelRatio);
      canvas.height = Math.round(height * pixelRatio);
      context.setTransform(pixelRatio, 0, 0, pixelRatio, 0, 0);
      ripples.current = ripples.current.filter(
        (ripple) => ripple.x <= width && ripple.y <= height
      );
      startAnimation.current?.();
    };

    const draw = (now: number) => {
      context.clearRect(0, 0, width, height);
      drawRipples(context, ripples.current, now);
    };

    const animate = (now: number) => {
      if (disposed) return;
      const elapsed = Math.min(64, now - lastFrame) / 1_000;
      lastFrame = now;
      const energy = averageLevel(levels.current);

      if (!playingRef.current) {
        const decay = Math.exp(-elapsed / 0.2);
        target.current.bass *= decay;
        target.current.mid *= decay;
        target.current.treble *= decay;
      }
      levels.current = interpolate(levels.current, target.current, elapsed);

      if (playingRef.current && energy > 0.02) {
        spawnBudget = Math.min(3, spawnBudget + elapsed * (0.8 + energy * 8));
        while (spawnBudget >= 1 && ripples.current.length < MAX_RIPPLES) {
          spawnBudget -= 1;
          spawnRipple(
            ripples.current,
            width,
            height,
            levels.current,
            appearance.colors,
            now
          );
        }
      } else {
        spawnBudget = 0;
      }

      ripples.current = ripples.current.filter(
        (ripple) => now - ripple.startedAt < ripple.duration
      );
      draw(now);

      const settled = ["bass", "mid", "treble"].every((band) => {
        const key = band as keyof SpectrumLevels;
        return Math.abs(levels.current[key] - target.current[key]) < 0.002;
      });
      frame =
        settled && ripples.current.length === 0
          ? 0
          : requestAnimationFrame(animate);
    };

    const ensureAnimation = () => {
      if (frame !== 0 || disposed) return;
      lastFrame = performance.now();
      frame = requestAnimationFrame(animate);
    };
    startAnimation.current = ensureAnimation;

    const appearanceObserver = new MutationObserver(() => {
      appearance = readAppearance(canvas);
      ensureAnimation();
    });
    appearanceObserver.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class", "data-palette"],
    });

    const resizeObserver = new ResizeObserver(resize);
    resizeObserver.observe(canvas);

    const handleReducedMotion = () => {
      reducedMotion = reducedMotionQuery.matches;
      if (reducedMotion) {
        ripples.current = [];
      }
      ensureAnimation();
    };
    reducedMotionQuery.addEventListener("change", handleReducedMotion);

    void listen<PlaybackSpectrumEvent>(
      MUSIC_EVENTS.playbackSpectrum,
      ({ payload }) => {
        if (
          !playingRef.current ||
          payload.stateVersion !== stateVersionRef.current
        ) {
          return;
        }
        target.current = {
          bass: clampLevel(payload.bass),
          mid: clampLevel(payload.mid),
          treble: clampLevel(payload.treble),
        };
        ensureAnimation();
      }
    ).then((stop) => {
      if (disposed) {
        stop();
      } else {
        unlisten = stop;
      }
    });

    resize();
    ensureAnimation();

    return () => {
      disposed = true;
      startAnimation.current = null;
      unlisten?.();
      appearanceObserver.disconnect();
      resizeObserver.disconnect();
      reducedMotionQuery.removeEventListener("change", handleReducedMotion);
      if (frame !== 0) cancelAnimationFrame(frame);
    };
  }, []);

  return (
    <canvas
      ref={surface}
      className="player-spectrum-backdrop"
      aria-hidden="true"
    />
  );
}

function readAppearance(element: HTMLElement): SpectrumAppearance {
  const style = window.getComputedStyle(element);
  return {
    colors: [
      readColor(style, "--spectrum-color-bass", "--chart-1"),
      readColor(style, "--spectrum-color-mid", "--chart-2"),
      readColor(style, "--spectrum-color-treble", "--chart-3"),
    ],
  };
}

function readColor(
  style: CSSStyleDeclaration,
  token: string,
  fallback: string
) {
  const value = style.getPropertyValue(token).trim();
  return value && !value.startsWith("var(")
    ? value
    : style.getPropertyValue(fallback).trim();
}

function spawnRipple(
  ripples: Ripple[],
  width: number,
  height: number,
  levels: SpectrumLevels,
  colors: SpectrumAppearance["colors"],
  now: number
) {
  const weights = [levels.bass, levels.mid, levels.treble];
  const total = weights[0] + weights[1] + weights[2];
  if (total <= 0) return;

  let choice = Math.random() * total;
  let band = 0;
  if (choice >= weights[0]) {
    choice -= weights[0];
    band = choice < weights[1] ? 1 : 2;
  }

  const strength = weights[band];
  const [minX, maxX] =
    band === 0 ? [0.05, 0.42] : band === 1 ? [0.29, 0.71] : [0.58, 0.95];
  const diameter = Math.min(width, height);
  ripples.push({
    x: width * (minX + Math.random() * (maxX - minX)),
    y: height * (0.24 + Math.random() * 0.52),
    startedAt: now,
    duration: 900 + strength * 850 + Math.random() * 240,
    radius: 16 + diameter * (0.2 + strength * 0.6),
    color: colors[band],
    lineWidth: RIPPLE_LINE_WIDTH,
    alpha: 0.2 + strength * 0.44,
  });
}

function drawRipples(
  context: CanvasRenderingContext2D,
  ripples: Ripple[],
  now: number
) {
  for (const ripple of ripples) {
    const progress = Math.min(1, (now - ripple.startedAt) / ripple.duration);
    const expansion = progress ** 1.18;
    const radius = 0.35 + ripple.radius * expansion;
    const fade = (1 - progress) ** 1.55;
    const appear = Math.min(1, progress / 0.045);

    context.save();
    context.strokeStyle = ripple.color;
    context.lineWidth = ripple.lineWidth;
    context.globalAlpha = ripple.alpha * fade * appear;
    context.beginPath();
    context.arc(ripple.x, ripple.y, radius, 0, Math.PI * 2);
    context.stroke();
    context.restore();
  }
}

function averageLevel(levels: SpectrumLevels) {
  return (levels.bass + levels.mid + levels.treble) / 3;
}

function clampLevel(value: number) {
  return Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0;
}

function interpolate(
  current: SpectrumLevels,
  target: SpectrumLevels,
  elapsed: number
): SpectrumLevels {
  const response = 1 - Math.exp(-elapsed / 0.075);
  return {
    bass: current.bass + (target.bass - current.bass) * response,
    mid: current.mid + (target.mid - current.mid) * response,
    treble: current.treble + (target.treble - current.treble) * response,
  };
}
