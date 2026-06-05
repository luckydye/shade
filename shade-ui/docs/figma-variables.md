# Shade Design Tokens

**Figma file:** https://www.figma.com/design/DAvdPrw1B2KhAUQWEVNCJJ/lkydy.dev

> This document describes the two-layer token system used in the Shade UI
> codebase.
>
> **Layer 1 — Primitives (`--color-*`)**: Raw color values (hex, rgba,
> gradients) that change between dark and light mode.
>
> **Layer 2 — Styles (`--style-*`)**: Semantic tokens that reference primitives
> via `var()`.  Components consume these via Tailwind v4 `@utility` wildcard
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

## 4. Color primitives — Base surfaces (solid)

Solid surface colours used as backdrops and backgrounds.

| CSS custom property | Figma variable | Dark | Light |
|---|---|---|---|
| `--color-surface-backdrop` | `Surface/Backdrop` | `#252527` | `#ffffff` |
| `--color-surface-background` | `Surface/Background` | `#000000` | `#e6e6e6` |
| `--color-surface-header` | `Surface/Header` | `#1b1b1b` | `#e6e6e6` |
| `--color-surface-solid-active` | `Surface/Active` | `#2f2f32` | `#ffffff` |
| `--color-surface-inactive` | `Surface/Inactive` | `#808080` | `#505050` |
| `--color-surface-input` | `Surface/Input` | `#1b1b1b` | `#e6e6e6` |
| `--color-surface-handle` | `Surface/Handle` | `#ffffff` | `#333333` |
| `--color-surface-item` | `Surface/Item` | `#262626` | `#fbfbfb` |

---

## 5. Color primitives — Base surfaces (alpha-blended)

| CSS custom property | Dark | Light |
|---|---|---|
| `--color-surface-subtle` | `rgba(255,255,255,0.02)` | `rgba(0,0,0,0.02)` |
| `--color-surface` | `rgba(255,255,255,0.04)` | `rgba(0,0,0,0.04)` |
| `--color-surface-hover` | `rgba(255,255,255,0.06)` | `rgba(0,0,0,0.06)` |
| `--color-surface-active` | `rgba(255,255,255,0.12)` | `rgba(0,0,0,0.11)` |

---

## 6. Color primitives — Base text

| CSS custom property | Dark | Light | Usage |
|---|---|---|---|
| `--color-text` | `#f5f5f4` | `#1c1917` | Primary text |
| `--color-text-strong` | `rgba(255,255,255,0.82)` | `rgba(0,0,0,0.82)` | Emphasis, headings |
| `--color-text-muted` | `rgba(255,255,255,0.62)` | `rgba(0,0,0,0.60)` | Secondary text, labels, values, icons |
| `--color-text-faint` | `rgba(255,255,255,0.40)` | `rgba(0,0,0,0.45)` | Placeholders, disabled, dim |

---

## 7. Color primitives — Base borders

| CSS custom property | Dark | Light |
|---|---|---|
| `--color-border-subtle` | `rgba(255,255,255,0.05)` | `rgba(0,0,0,0.06)` |
| `--color-border` | `rgba(255,255,255,0.06)` | `rgba(0,0,0,0.07)` |
| `--color-border-active` | `rgba(255,255,255,0.18)` | `rgba(0,0,0,0.22)` |

---

## 8. Color primitives — App chrome

| CSS custom property | Dark | Light |
|---|---|---|
| `--color-app-bg` | `linear-gradient(180deg, #050505 0%, #0c0c0c 100%)` | `linear-gradient(180deg, #f0f0f0 0%, #e8e8e8 100%)` |
| `--color-app-bg-highlight` | `rgba(255,255,255,0.06)` | `rgba(0,0,0,0.03)` |
| `--color-toolbar` | `rgba(4,4,4,0.94)` | `rgba(240,240,238,0.94)` |
| `--color-panel` | `rgba(17,17,17,0.92)` | `rgba(228,228,226,0.92)` |
| `--color-input` | `rgba(0,0,0,0.30)` | `rgba(255,255,255,0.65)` |

> **Note:** The background token is used as the start color of a gradient.
> Figma cannot store CSS gradients in color variables; store the start color
> and document the gradient in the variable description.

---

## 9. Color primitives — Primary

Derived from the Figma **Primary** style (purple accent). Constant across modes.

| CSS custom property | Value |
|---|---|
| `--color-primary-50` | `#D6BFDE` |
| `--color-primary-100` | `#9949B6` |
| `--color-primary-500` | `#A25EBB` |
| `--color-primary-700` | `#78378F` |

---

## 10. Color primitives — Secondary

Derived from the Figma **Secondary** style (light purple accent). Constant across modes.

| CSS custom property | Value |
|---|---|
| `--color-secondary-50` | `#E0D1E6` |
| `--color-secondary-500` | `#F0F2F5` |
| `--color-secondary-700` | `#78378F` |

---

## 11. Color primitives — Danger

| CSS custom property | Dark | Light |
|---|---|---|
| `--color-danger-300` | `#fca5a5` | `#fca5a5` |
| `--color-danger-400` | `#f87171` | `#dc2626` |
| `--color-danger-500` | `#dc2626` | `#dc2626` |
| `--color-danger-600` | `#b91c1c` | `#b91c1c` |

---

## 12. Color primitives — Button

| CSS custom property | Dark | Light |
|---|---|---|
| `--color-button-fill` | `#f5f5f4` | `#1c1917` |
| `--color-button-text` | `#0c0a09` | `#fafaf9` |
| `--color-button-hover` | `#ffffff` | `#0c0a09` |

---

## 13. Style tokens

All `--style-*` tokens reference `--color-*` primitives via `var()`.  They are
what components actually consume.

| Style token | References primitive |
|---|---|
| `--style-surface-backdrop` | `var(--color-surface-backdrop)` |
| `--style-surface` | `var(--color-surface)` |
| `--style-surface-hover` | `var(--color-surface-hover)` |
| `--style-surface-active` | `var(--color-surface-active)` |
| `--style-text` | `var(--color-text)` |
| `--style-text-strong` | `var(--color-text-strong)` |
| `--style-text-muted` | `var(--color-text-muted)` |
| `--style-text-faint` | `var(--color-text-faint)` |
| `--style-border` | `var(--color-border)` |
| `--style-border-active` | `var(--color-border-active)` |
| `--style-panel` | `var(--color-panel)` |
| `--style-toolbar` | `var(--color-toolbar)` |
| `--style-input` | `var(--color-input)` |
| `--style-surface-primary` | `var(--color-primary-500)` |
| `--style-text-primary` | `var(--color-primary-50)` |
| `--style-border-primary` | `var(--color-primary-100)` |
| `--style-text-danger` | `var(--color-danger-400)` |
| `--style-button-fill-base` | `var(--color-button-fill)` |

> **Full list**: see `theme.css` for all style-to-color mappings.

---

## 14. Shadow

| CSS custom property | Value |
|---|---|
| `--shadow-floating` | `0 8px 24px rgba(0,0,0,0.20)` |
| `--shadow-floating-md` | `0 12px 32px rgba(0,0,0,0.18)` |
| `--shadow-floating-lg` | `0 12px 32px rgba(0,0,0,0.22)` |
| `--shadow-floating-heavy` | `0 8px 24px rgba(0,0,0,0.28)` |
| `--shadow-toast` | `0 8px 24px rgba(0,0,0,0.20), inset 0 0 0 1px var(--style-border)` |
| `--shadow-drag-cursor` | `0 0 0 3px rgba(96,165,250,0.18)` |
| `--drop-shadow-label` | `0 1px 2px rgba(0,0,0,0.80)` |

---

## 15. Component-local tokens **[LOCAL — do NOT add to Figma]**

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

Components consume **style tokens** via Tailwind v4 `@utility` wildcard classes:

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
- [ ] **Component-local** — intentionally skipped (see section 15)
