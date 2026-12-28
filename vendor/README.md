# vendor

`gpui-pre-windows` 0.3.12 (Apache-2.0) with two changed lines in `src/directx_renderer.rs`:

- `CreateTargetForHwnd(hwnd, true)`: our interface is drawn over child windows, so controls can float over the video.
- The empty window is see-through instead of white, so the video shows where we draw nothing.

When gpui-kit is updated, copy the new version and make the two changes again.
