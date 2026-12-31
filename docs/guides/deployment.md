# Personal VPS deployment

Run `itb serve` on localhost. Use Nginx or Caddy to terminate HTTPS and proxy requests.

```text
Internet (HTTPS) -> Nginx or Caddy -> 127.0.0.1:8080 -> itb serve
```

`itb serve` has no built-in TLS, ACME certificate issuance, user management or S3 endpoints.

## Token

Use one long random token. Restrict the environment file to root for systemd.

```bash
sudo install -d -m 700 /etc/itb
sudo sh -ec 'umask 077; set -C; token=$(openssl rand -hex 32); printf "ITB_API_TOKEN=%s\n" "$token" > /etc/itb/itb.env'
```

Do not put the token on the `itb serve` command line. `--no-auth` is only for local development and refuses non-loopback addresses.

## systemd

```ini
[Unit]
Description=Image Tool Box API
After=network.target

[Service]
Type=simple
User=itb
Group=itb
EnvironmentFile=/etc/itb/itb.env
ExecStart=/usr/local/bin/itb serve --addr 127.0.0.1:8080
Restart=on-failure
RestartSec=5
NoNewPrivileges=true
PrivateTmp=true

[Install]
WantedBy=multi-user.target
```

Create the service user and group before starting the unit. Run `sudo systemctl daemon-reload`. Run `sudo systemctl enable --now itb`. Check `curl http://127.0.0.1:8080/api/v1/health`.

Allow enough temporary disk space for concurrent image transfers and animation frames. Block new requests at the proxy before maintenance.

## Nginx

```nginx
server {
    listen 443 ssl;
    server_name itb.example.com;

    client_max_body_size 64m;
    client_body_timeout 60s;

    location / {
        proxy_pass http://127.0.0.1:8080;

        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;

        proxy_read_timeout 180s;
        proxy_send_timeout 180s;
    }
}
```

`client_max_body_size` should match or slightly exceed the `itb serve --max-upload` value, otherwise Nginx rejects large uploads before `itb` can return its structured `413` response. TLS certificate setup is not covered here.

## Caddy

```caddy
itb.example.com {
    reverse_proxy 127.0.0.1:8080
}
```

Caddy manages HTTPS certificates automatically. Review the Caddy request and timeout settings whenever the service limits change.
