# Shade

Shade is a general purpose image editing library, including a professional editor interface for web and desktop.

Its built from some grounded building blocks, that can be used indivudually to build custom image editing experiences.

The shade-lib includes the core editing operations responsible for correct in-colorspace operations. Combined with shade-io, responsible for loading, encoding and decoding images + database storage, it provides a integrateable editing experience for web and desktop.

The base library then is used with, for example, shade-cli, shade-web or shade-gpui, to actually build interfaces for it.
