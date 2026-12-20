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

产物在 `dist/`。生产由 `xgrass-server` 按 Host（默认 `chat-admin.example.com`，`XGRASS_ADMIN_HOSTS`）同源托管 `XGRASS_ADMIN_DIR`（容器内 `/app/admin`）；`Dockerfile.server` 会同时构建 UI 与 admin 并复制到 `/app/admin`，共享边缘 Caddy 站点块见 `deploy/docker/Caddyfile.site`（`CHAT_ADMIN_SITE`）。

## 页面

- `/login`：邮箱 + 密码登录；校验管理员角色。
- `/`：总览统计卡片（`GET /v1/admin/stats`）。
- `/invites`：邀请码列表、搜索、生成（次数/过期时间/备注）、复制与撤销。
- `/users`：用户列表、搜索、分页、禁用/启用、角色调整。

管理 API 均要求管理员 Web 会话（写操作还需要 `X-CSRF-Token`）；桌面 Bearer/PAT 不能访问 `/v1/admin/*`。
