# CORS

CORS decides which other sites' JavaScript may call your app. By default `/api/*` answers any site and nothing else answers CORS requests.

`config/cors.toml`:

```toml
paths = ["/api/*"]
allowed_origins = ["https://app.example.com", "*.example.com"]   # "*" for any site
allowed_methods = ["*"]
allowed_headers = ["*"]
exposed_headers = ["x-total"]        # response headers scripts may read
max_age = 3600                       # seconds a browser may keep a preflight answer
supports_credentials = true          # allow cookies; then origins can't be "*"
```

Preflight `OPTIONS` requests are answered before routing. A site not on the list gets no CORS headers, so its browser blocks the response.
