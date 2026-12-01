# Probe 3: gateway connectivity

## 1. POST to the gateway's `/mcp` endpoint

- HTTP status: 401
- curl exit code: 0
- Proxy text:
  - `CONNECT tunnel: HTTP/1.1 negotiated`
  - `Establish HTTP proxy tunnel to <gateway>:443`
  - `HTTP/1.1 200 Connection Established` (the proxy allowed the tunnel)
  - Response over the tunnel: `HTTP/2 401`
- No 403, "blocked" or connection reset appeared.

## 2. Environment network policy

- Network access mode: limited
- Custom allowed hosts: 1
