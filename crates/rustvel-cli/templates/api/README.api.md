## API

This app has no pages and no JavaScript build: it answers JSON. Every request under `/api` is signed with a token.

```sh
curl -X POST http://127.0.0.1:8000/api/register \
  -H 'Content-Type: application/json' \
  -d '{"name":"Ann","email":"ann@example.com","password":"password1","password_confirmation":"password1"}'

curl http://127.0.0.1:8000/api/user -H 'Authorization: Bearer <token>'
```

| Method | Path | |
| --- | --- | --- |
| POST | `/api/register` | Make an account, get a token |
| POST | `/api/tokens` | Sign in with `email`, `password` and `device`, get a token |
| GET | `/api/user` | The signed-in user |
| POST | `/api/logout` | Revoke the user's tokens |

Add your own routes in `routes/api.rs`. `rustvel make:model Post -m` and `rustvel make:controller Post --resource` write the rest.
