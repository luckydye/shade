# gpui-pre-macos

gpui-pre's macOS platform, vendored from crates.io `gpui-pre-macos` 0.3.11
(Apache-2.0) and swapped in through `[patch.crates-io]` in the workspace
`Cargo.toml`.

Local changes to upstream files:

- `window.rs`: windows also accept drags out of web browsers, which carry image
  data (`public.png`, `public.jpeg`, `public.tiff`) or a link (`public.url`) instead
  of file paths. Such a drag is offered as one `ExternalPaths` file in a per-drag
  temp directory, written on drop: the image, or an Internet Shortcut (`.url`)
  holding the link for the app to fetch.
