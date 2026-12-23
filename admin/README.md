# Xgrass Chat 管理后台

与 `xgrass-mp/admin` 同一套技术栈与视觉语言：

Vite 8 + React 19 + TypeScript + React Compiler + Tailwind CSS 4 + Radix/shadcn 风格基础组件 + TanStack Router/Query/Table + Zustand。

## 本地开发

先启动 Chat Server（默认 `127.0.0.1:3100`，需要 MySQL 与 `XGRASS_SERVER_DATABASE_URL`），并准备管理员账号：

```bash
cargo run -p xgrass-server -- create-user --email admin@example.com --password 'strong-password' --admin
cargo run -p xgrass-server -- serve
```

再启动管理后台：

```bash
pnpm install
pnpm dev      # Vite 默认端口；/v1 代理到 http://127.0.0.1:3100
```

登录使用 `POST /v1/auth/login`（同源 HttpOnly 会话 Cookie + CSRF Cookie），登录后请求 `GET /v1/auth/me` 校验 `user.role === "admin"`，非管理员会被登出并拒绝进入。

## 构建

```bash
pnpm build    # vite build && tsc -b
pnpm lint     # oxlint
```

产物在 `dist/`。生产由独立静态镜像 `xgrass-chat-admin`（Caddy `:80`、`/srv/index.html`、`Cache-Control: no-store`；容器内不反代 `/v1`）提供 SPA，共享边缘 Caddy 在 `chat-admin.example.com` 同域把 GET/HEAD 交给 `CHAT_ADMIN_UPSTREAM`（默认 `127.0.0.1:8082`）、把 `/v1/*` 交给 `CHAT_UPSTREAM`（`127.0.0.1:3100`）；`api.ts` 保持 `VITE_API_BASE` 为空与 `same-origin`，不直连 `chat-server.example.com`。站点片段见 `deploy/docker/Caddyfile.site`，Compose 见 `deploy/docker/compose.control.yaml`。

## 页面

- `/login`：邮箱 + 密码登录；校验管理员角色。
- `/`：总览统计卡片（`GET /v1/admin/stats`）。
- `/invites`：邀请码列表、搜索、生成（次数/过期时间/备注）、复制与撤销。
- `/users`：用户列表、搜索、分页、禁用/启用、角色调整。

管理 API 均要求管理员 Web 会话（写操作还需要 `X-CSRF-Token`）；桌面 Bearer/PAT 不能访问 `/v1/admin/*`。
