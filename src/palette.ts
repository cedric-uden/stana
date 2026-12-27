/**
 * One hue per top-level entry, faded toward the background ring by ring.
 * The hue order is chosen so neighbours stay distinguishable with color
 * vision deficiency, so don't reorder it.
 */
const THEMES = {
  light: {
    surface: "#ffffff",
    ink: "#191919",
    neutral: "#8a8f98",
    hues: ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2", "#ec4647"],
  },
  dark: {
    surface: "#191919",
    ink: "#efefef",
    neutral: "#7d828b",
    hues: ["#338ced", "#e76624", "#00a888", "#d28e05", "#e24d8b", "#0aac23", "#9887ef", "#eb6263"],
  },
};

export type ThemeName = keyof typeof THEMES;
type Lab = [number, number, number];

const FADE = [0, 0.2, 0.38, 0.53, 0.65, 0.74];

function toLab(hex: string): Lab {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

function toCss([L, a, b]: Lab): string {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const rgb = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ].map((c) => {
    const v = Math.min(1, Math.max(0, c));
    return Math.round(255 * (v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055));
  });
  return `rgb(${rgb.join(" ")})`;
}

const mix = (a: Lab, b: Lab, t: number) => a.map((v, i) => v + (b[i] - v) * t) as Lab;

export interface Fill {
  base: string;
  hover: string;
  /** readable text color on `base` */
  text: string;
}

export interface Palette {
  surface: string;
  ink: string;
  fill(branch: number | null, depth: number): Fill;
}

function build(name: ThemeName): Palette {
  const theme = THEMES[name];
  const surface = toLab(theme.surface);
  const ink = toLab(theme.ink);
  const table = [...theme.hues, theme.neutral].map((hex) =>
    FADE.map((t): Fill => {
      const lab = mix(toLab(hex), surface, t);
      return { base: toCss(lab), hover: toCss(mix(lab, ink, 0.22)), text: lab[0] > 0.63 ? "#191919" : "#ffffff" };
    }),
  );
  return {
    surface: theme.surface,
    ink: theme.ink,
    fill: (branch, depth) => table[branch ?? theme.hues.length][Math.min(depth, FADE.length - 1)],
  };
}

export const palettes: Record<ThemeName, Palette> = { light: build("light"), dark: build("dark") };
