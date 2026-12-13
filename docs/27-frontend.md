# Frontend and Vite

New apps work without Node: the starter's CSS is a plain file in `public/css`. When you want a build step (npm
packages, TypeScript, Tailwind, hot reloading), the app is ready for Vite.

```sh
npm install
rustvel dev            # the server with --watch, and Vite, together
npm run build          # before deploying: hashed files in public/build
```

## In templates

```html
<head>
  @vite("resources/js/app.js")
  @vite(["resources/js/app.js", "resources/css/app.css"])
</head>
```

While `npm run dev` runs, Vite writes its address to `public/hot` and the tags point at the dev server, with hot
reloading. After `npm run build` they point at the files in `public/build/.vite/manifest.json`. With neither,
`@vite` adds nothing, so the page still works.

`vite.config.js` comes with a small plugin that does three things: writes `public/hot`, reloads the browser when a
template or translation changes, and reloads again after `rustvel dev` restarts the server for a Rust change.

## Entry points

Add files to the `entries` list in `vite.config.js`. CSS imported from JavaScript is picked up from the manifest
too.

## React

`rustvel new app --react` makes the same app with its pages in React. See [React](react.html).
