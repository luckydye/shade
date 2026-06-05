# Shade Design Tokens

**Figma file:** https://www.figma.com/design/DAvdPrw1B2KhAUQWEVNCJJ/lkydy.dev

> This document describes the style-based token system used in the Shade UI
> codebase. Colours are organised into **styles** (Base, Primary, Secondary,
> Danger, etc.) rather than flat semantic categories. Each style defines a
> coherent set of Surface, Text and Border colours.
>
> In code, style tokens are consumed via Tailwind v4 `@utility` wildcard
> classes: `style-surface-hover`, `style-text-muted`, `style-border-active`,
> etc.

---

## How to read this document

Each section lists the CSS custom property name (used in `theme.css` and
components) alongside the recommended Figma variable name. Where a variable has
dark/light modes, both values are shown.

---

## 1. Spacing

| CSS custom property | Figma variable | Value |
|---|---|---|
| `--spacing-5xs` | `Spacing/5XS` | `4px` (0.25rem) |
| `--spacing-4xs` | `Spacing/4XS` | `8px` (0.5rem) |
| `--spacing-3xs` | `Spacing/3XS` | `12px` (0.75rem) |
| `--spacing-2xs` | `Spacing/2XS` | `16px` (1rem) |
| `--spacing-xs` | `Spacing/XS` | `20px` (1.25rem) |
| `--spacing-s` | `Spacing/S` | `24px` (1.5rem) |
| `--spacing-m` | `Spacing/M` | `32px` (2rem) |
| `--spacing-l` | `Spacing/L` | `40px` (2.5rem) |
| `--spacing-xl` | `Spacing/XL` | `48px` (3rem) |

---

## 2. Radius

| CSS custom property | Figma variable | Value |
|---|---|---|
| `--radius-5xs` | `Radius/5XS` | `2px` (0.125rem) |
| `--radius-4xs` | `Radius/4XS` | `4px` (0.25rem) |
| `--radius-xs` | `Radius/XS` | `3px` (0.1875rem) |
| `--radius-sm` | `Radius/SM` | `6px` (0.375rem) |
| `--radius-md` | `Radius/MD` | `8px` (0.5rem) |
| `--radius-lg` | `Radius/LG` | `12px` (0.75rem) |
| `--radius-xl` | `Radius/XL` | `16px` (1rem) |
| `--radius-2xl` | `Radius/2XL` | `22px` (1.375rem) |
| `--radius-full` | `Radius/Full` | `100px` (6.25rem) |

---

## 3. Numbers

| CSS custom property | Figma variable | Value |
|---|---|---|
| `--number-viewport-width` | `Number/ViewportWidth` | `128rem` |
| `--number-site-width` | `Number/SiteWidth` | `100rem` |

---

## 4. Surface primitives

Solid surface colours used as backdrops and backgrounds. These are distinct
from the alpha-blended semantic surfaces defined under each style.

| CSS custom property | Figma variable | Dark | Light |
|---|---|---|---|
| `--style-base-surface-backdrop` | `Surface/Backdrop` | `#252527` | `#ffffff` |
| `--style-base-surface-background` | `Surface/Background` | `#000000` | `#e6e6e6` |
| `--style-base-surface-header` | `Surface/Header` | `#1b1b1b` | `#e6e6e6` |
| `--style-base-surface-solid-active` | `Surface/Active` | `#2f2f32` | `#ffffff` |
| `--style-base-surface-inactive` | `Surface/Inactive` | `#808080` | `#505050` |
| `--style-base-surface-input` | `Surface/Input` | `#1b1b1b` | `#e6e6e6` |
| `--style-base-surface-handle` | `Surface/Handle` | `#ffffff` | `#333333` |
| `--style-base-surface-item` | `Surface/Item` | `#262626` | `#fbfbfb` |

---

## 5. Base style

The default style used for most UI surfaces, text and borders.

### 5.1 Base — Surfaces (alpha-blended)

| CSS custom property | Dark | Light |
|---|---|---|
| `--style-base-surface-subtle` | `rgba(255,255,255,0.02)` | `rgba(0,0,0,0.02)` |
| `--style-base-surface` | `rgba(255,255,255,0.04)` | `rgba(0,0,0,0.04)` |
| `--style-base-surface-hover` | `rgba(255,255,255,0.06)` | `rgba(0,0,0,0.06)` |
| `--style-base-surface-active` | `rgba(255,255,255,0.12)` | `rgba(0,0,0,0.11)` |

> **Note:** The `active` surface doubles as `selected` state.

### 5.2 Base — Text

| CSS custom property | Dark | Light | Usage |
|---|---|---|---|
| `--style-base-text` | `#f5f5f4` | `#1c1917` | Primary text |
| `--style-base-text-strong` | `rgba(255,255,255,0.82)` | `rgba(0,0,0,0.82)` | Emphasis, headings |
| `--style-base-text-muted` | `rgba(255,255,255,0.62)` | `rgba(0,0,0,0.60)` | Secondary text, labels, values, icons |
| `--style-base-text-faint` | `rgba(255,255,255,0.40)` | `rgba(0,0,0,0.45)` | Placeholders, disabled, dim, subtle |

> **Note:** `muted` covers secondary, values, icons and unit text.
> `faint` covers placeholders, disabled states, dim icons and subtle labels.

### 5.3 Base — Borders

| CSS custom property | Dark | Light |
|---|---|---|
| `--style-base-border-subtle` | `rgba(255,255,255,0.05)` | `rgba(0,0,0,0.06)` |
| `--style-base-border` | `rgba(255,255,255,0.06)` | `rgba(0,0,0,0.07)` |
| `--style-base-border-active` | `rgba(255,255,255,0.18)` | `rgba(0,0,0,0.22)` |

> **Note:** The default `border` covers medium weight and dashed borders.
> `subtle` covers soft borders.

---

## 6. App chrome

| CSS custom property | Dark | Light |
|---|---|---|
| `--style-app-bg` | `linear-gradient(180deg, #050505 0%, #0c0c0c 100%)` | `linear-gradient(180deg, #f0f0f0 0%, #e8e8e8 100%)` |
| `--style-app-bg-highlight` | `rgba(255,255,255,0.06)` | `rgba(0,0,0,0.03)` |
| `--style-toolbar` | `rgba(4,4,4,0.94)` | `rgba(240,240,238,0.94)` |
| `--style-panel` | `rgba(17,17,17,0.92)` | `rgba(228,228,226,0.92)` |
| `--style-input` | `rgba(0,0,0,0.30)` | `rgba(255,255,255,0.65)` |

> **Note:** The background token is used as the start color of a gradient.
> Figma cannot store CSS gradients in color variables; store the start color
> and document the gradient in the variable description.

---

## 7. Primary style

Derived from the Figma **Primary** style (purple accent).

| CSS custom property | Value |
|---|---|
| `--style-surface-primary` | `#A25EBB` |
| `--style-surface-primary-subtle` | `#D6BFDE` |
| `--style-text-primary` | `#FFFFFF` |
| `--style-text-primary-muted` | `#D6BFDE` |
| `--style-border-primary` | `#9949B6` |

---

## 8. Secondary style

Derived from the Figma **Secondary** style (light purple accent).

| CSS custom property | Value |
|---|---|
| `--style-surface-secondary` | `#F0F2F5` |
| `--style-surface-secondary-subtle` | `#E0D1E6` |
| `--style-text-secondary` | `#78378F` |
| `--style-text-secondary-muted` | `#9949B6` |
| `--style-border-secondary` | `#D6BFDE` |

---

## 9. Button (Base)

| CSS custom property | Dark | Light |
|---|---|---|
| `--style-button-fill-base` | `#f5f5f4` | `#1c1917` |
| `--style-button-text-base` | `#0c0a09` | `#fafaf9` |
| `--style-button-hover-base` | `#ffffff` | `#0c0a09` |

---

## 10. Danger

| CSS custom property | Dark | Light |
|---|---|---|
| `--style-text-danger` | `#f87171` | `#dc2626` |
| `--style-border-danger` | `rgba(239,68,68,0.30)` | `rgba(220,38,38,0.35)` |
| `--style-text-danger-hover` | `#fca5a5` | `#b91c1c` |
| `--style-border-danger-hover` | `rgba(239,68,68,0.50)` | `rgba(220,38,38,0.55)` |

---

## 11. Shadow

| CSS custom property | Value |
|---|---|
| `--shadow-floating` | `0 8px 24px rgba(0,0,0,0.20)` |
| `--shadow-floating-md` | `0 12px 32px rgba(0,0,0,0.18)` |
| `--shadow-floating-lg` | `0 12px 32px rgba(0,0,0,0.22)` |
| `--shadow-floating-heavy` | `0 8px 24px rgba(0,0,0,0.28)` |
| `--shadow-toast` | `0 8px 24px rgba(0,0,0,0.20), inset 0 0 0 1px var(--style-base-border-medium)` |
| `--shadow-drag-cursor` | `0 0 0 3px rgba(96,165,250,0.18)` |
| `--drop-shadow-label` | `0 1px 2px rgba(0,0,0,0.80)` |

---

## 12. Component-local tokens **[LOCAL — do NOT add to Figma]**

These are private to individual components and live only in code.

### Curve editor (`inspector/CurveEditorBase.tsx`)

| CSS custom property |
|---|
| `--curve-bg` |
| `--curve-mid-line` |
| `--curve-guide` |
| `--curve-guide-mid` |
| `--curve-stroke` |
| `--curve-histogram` |
| `--curve-point-stroke` |
| `--curve-label` |

### Vectorscope (`ColorWheel.tsx`)

| CSS custom property |
|---|
| `--vectorscope-bg` |
| `--vectorscope-guide` |
| `--vectorscope-guide-soft` |
| `--vectorscope-graph` |
| `--vectorscope-center` |
| `--vectorscope-point-stroke` |
| `--vectorscope-point-shadow` |
| `--vectorscope-srgb-fill` |
| `--vectorscope-srgb-stroke` |

### Slider (`Slider.tsx`)

| CSS custom property |
|---|
| `--slider-track` |
| `--slider-notch` |
| `--slider-thumb-border` |
| `--slider-thumb-shadow` |

### Scrollbar (`media-scroll` class)

| CSS custom property |
|---|
| `--scrollbar-thumb` |
| `--scrollbar-track` |
| `--scrollbar-thumb-hover` |

### Canvas (`Viewport.tsx`)

| CSS custom property |
|---|
| `--canvas-bg` |
| `--canvas-highlight` |

---

## Usage in code

Components consume style tokens via Tailwind v4 `@utility` wildcard classes:

```tsx
<div class="style-surface style-text style-border">
```

State modifiers work as expected:

```tsx
<button class="style-surface hover:style-surface-hover style-text-muted hover:style-text">
```

The wildcard generates utilities for every token suffix:

```tsx
<div class="style-surface-active">   <!-- bg = var(--style-surface-active) -->
<div class="style-text-strong">        <!-- color = var(--style-text-strong) -->
<div class="style-border-subtle">      <!-- border-color = var(--style-border-subtle) -->
```

Convenience `@utility` classes are also available for multi-property combinations:

```tsx
<div class="style-base">       <!-- sets bg, text, border to Base -->
<div class="style-primary">    <!-- sets bg, text, border to Primary -->
<div class="style-danger">     <!-- sets color and border to Danger -->
```

---

## Auditing checklist

Use this checklist to verify the Figma file is in sync with the codebase:

- [ ] **Spacing** — 9 number variables (5XS through XL)
- [ ] **Radius** — 9 number variables (5XS through Full)
- [ ] **Numbers** — 2 number variables (ViewportWidth, SiteWidth)
- [ ] **Surface/Primitives** — 8 color variables with dark/light modes
- [ ] **Base/Surface** — 4 color variables with dark/light modes
- [ ] **Base/Text** — 4 color variables with dark/light modes
- [ ] **Base/Border** — 3 color variables with dark/light modes
- [ ] **App** — 5 color variables with dark/light modes
- [ ] **Button** — 3 color variables with dark/light modes
- [ ] **Danger** — 4 color variables with dark/light modes
- [ ] **Shadow** — 7 effect/string variables
- [ ] **Component-local** — intentionally skipped (see section 12)
