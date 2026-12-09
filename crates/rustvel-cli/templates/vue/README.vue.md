## Vue

This app's pages are Vue components in `resources/js/Pages`, served through Inertia: routes, controllers,
validation and auth stay in Rust, and a controller returns `inertia::render("Dashboard", props)` instead of a view.

```sh
npm install
rustvel dev          # the server and Vite together, with hot reloading
npm run build        # before deploying
```
