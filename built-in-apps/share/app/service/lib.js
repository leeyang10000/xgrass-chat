"use strict";

const crypto = require("crypto");
const fs = require("fs");
const path = require("path");

const MAX_PAD_BYTES = 1_000_000;
const MAX_FILE_BYTES = 16 * 1024 * 1024;
const MAX_FILES = 200;
const MAX_NAME = 200;
const TEXT_PREVIEW_BYTES = 200 * 1024;

function sanitizeFileName(raw) {
  let name = String(raw == null ? "" : raw).replace(/\\/g, "/");
  const slash = name.lastIndexOf("/");
  if (slash !== -1) name = name.slice(slash + 1);
  name = name.replace(/[\u0000-\u001f\u007f]/g, "").trim();
  if (!name || name === "." || name === "..") return "";
  if (name.length > MAX_NAME) {
    const dot = name.lastIndexOf(".");
    const ext = dot > 0 && dot > name.length - 21 ? name.slice(dot) : "";
    name = name.slice(0, MAX_NAME - ext.length) + ext;
  }
  return name;
}

function uniqueName(existing, wanted) {
  const name = sanitizeFileName(wanted);
  if (!name) return "";
  const names = new Set((existing || []).map((item) => item && item.name).filter(Boolean));
  if (!names.has(name)) return name;
  const dot = name.lastIndexOf(".");
  const stem = dot > 0 ? name.slice(0, dot) : name;
  const ext = dot > 0 ? name.slice(dot) : "";
  let i = 2;
  while (names.has(`${stem} (${i})${ext}`)) i += 1;
  return `${stem} (${i})${ext}`;
}

function formatBytes(n) {
  const value = Number(n);
  if (!Number.isFinite(value) || value < 0) return "0 B";
  if (value < 1024) return `${Math.round(value)} B`;
  const units = ["KB", "MB", "GB"];
  let size = value / 1024;
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024;
    unit += 1;
  }
  const digits = size >= 10 || unit === 0 ? 0 : 1;
  return `${size.toFixed(digits)} ${units[unit]}`;
}

function isProbablyText(buffer) {
  if (!buffer || !buffer.length) return true;
  const sample = buffer.subarray(0, Math.min(buffer.length, 8192));
  if (sample.includes(0)) return false;
  let odd = 0;
  for (let i = 0; i < sample.length; i += 1) {
    const c = sample[i];
    if (c < 9 || (c > 13 && c < 32)) odd += 1;
  }
  return odd / sample.length < 0.02;
}

function newId() {
  return crypto.randomBytes(8).toString("hex");
}

function readJson(file, fallback) {
  try {
    return JSON.parse(fs.readFileSync(file, "utf8"));
  } catch {
    return fallback;
  }
}

function writeJson(file, value) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = `${file}.${process.pid}.tmp`;
  fs.writeFileSync(tmp, `${JSON.stringify(value, null, 2)}\n`);
  try {
    fs.renameSync(tmp, file);
  } catch {
    fs.writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
    try {
      fs.unlinkSync(tmp);
    } catch {
      /* ignore */
    }
  }
}

function normalizePad(raw) {
  const text = raw && typeof raw.text === "string" ? raw.text : "";
  const rev = raw && Number.isInteger(raw.rev) && raw.rev >= 0 ? raw.rev : 0;
  const updatedAt = raw && Number.isFinite(raw.updatedAt) ? raw.updatedAt : 0;
  return { text, rev, updatedAt };
}

function normalizeFile(raw) {
  if (!raw || typeof raw !== "object") return null;
  const id = typeof raw.id === "string" && /^[a-f0-9]{16}$/.test(raw.id) ? raw.id : null;
  const name = sanitizeFileName(raw.name);
  if (!id || !name) return null;
  return {
    id,
    name,
    size: Number.isFinite(raw.size) && raw.size >= 0 ? Math.floor(raw.size) : 0,
    mime: typeof raw.mime === "string" && raw.mime.trim() ? raw.mime.trim().slice(0, 120) : "application/octet-stream",
    updatedAt: Number.isFinite(raw.updatedAt) ? raw.updatedAt : 0,
  };
}

function createStore(dataDir) {
  if (!dataDir) throw new Error("XGRASS_APP_DATA is required");
  const root = path.resolve(String(dataDir));
  const filesDir = path.join(root, "files");
  const padPath = path.join(root, "pad.json");
  const indexPath = path.join(root, "files.json");
  fs.mkdirSync(filesDir, { recursive: true });

  let pad = normalizePad(readJson(padPath, { text: "", rev: 0, updatedAt: 0 }));
  let files = (readJson(indexPath, { files: [] }).files || []).map(normalizeFile).filter(Boolean);
  let chain = Promise.resolve();

  function exclusive(fn) {
    const next = chain.then(fn, fn);
    chain = next.then(
      () => undefined,
      () => undefined,
    );
    return next;
  }

  function persistPad() {
    writeJson(padPath, pad);
  }

  function persistFiles() {
    writeJson(indexPath, { files });
  }

  function filePath(id) {
    return path.join(filesDir, id);
  }

  return {
    snapshot() {
      return { pad: { ...pad }, files: files.map((item) => ({ ...item })) };
    },
    readPad() {
      return { ...pad };
    },
    writePad(text) {
      if (typeof text !== "string") {
        const error = new Error("text must be a string");
        error.code = "INVALID_ARGUMENTS";
        throw error;
      }
      if (Buffer.byteLength(text, "utf8") > MAX_PAD_BYTES) {
        const error = new Error("pad is too large");
        error.code = "PAYLOAD_TOO_LARGE";
        throw error;
      }
      pad = { text, rev: pad.rev + 1, updatedAt: Date.now() };
      persistPad();
      return { ...pad };
    },
    listFiles() {
      return files.map((item) => ({ ...item }));
    },
    getFile(id) {
      const meta = files.find((item) => item.id === id);
      if (!meta) {
        const error = new Error("file not found");
        error.code = "NOT_FOUND";
        throw error;
      }
      const body = fs.readFileSync(filePath(id));
      return { meta: { ...meta }, body };
    },
    putFile(name, body, mime) {
      const buffer = Buffer.isBuffer(body) ? body : Buffer.from(body || "");
      if (buffer.length > MAX_FILE_BYTES) {
        const error = new Error("file is too large");
        error.code = "PAYLOAD_TOO_LARGE";
        throw error;
      }
      const wanted = sanitizeFileName(name);
      if (!wanted) {
        const error = new Error("file name is required");
        error.code = "INVALID_ARGUMENTS";
        throw error;
      }
      const now = Date.now();
      const type = typeof mime === "string" && mime.trim() ? mime.trim().slice(0, 120) : "application/octet-stream";
      const existing = files.find((item) => item.name === wanted);
      if (existing) {
        fs.writeFileSync(filePath(existing.id), buffer);
        existing.size = buffer.length;
        existing.mime = type;
        existing.updatedAt = now;
        persistFiles();
        return { ...existing };
      }
      if (files.length >= MAX_FILES) {
        const error = new Error("too many files");
        error.code = "RESOURCE_BUSY";
        throw error;
      }
      const id = newId();
      fs.writeFileSync(filePath(id), buffer);
      const meta = { id, name: wanted, size: buffer.length, mime: type, updatedAt: now };
      files = files.concat(meta).sort((a, b) => b.updatedAt - a.updatedAt || a.name.localeCompare(b.name));
      persistFiles();
      return { ...meta };
    },
    deleteFile(id) {
      const index = files.findIndex((item) => item.id === id);
      if (index === -1) {
        const error = new Error("file not found");
        error.code = "NOT_FOUND";
        throw error;
      }
      files = files.filter((item) => item.id !== id);
      persistFiles();
      try {
        fs.unlinkSync(filePath(id));
      } catch {
        /* already gone */
      }
    },
    exclusive,
  };
}

function statusFor(code) {
  if (code === "INVALID_ARGUMENTS") return 400;
  if (code === "NOT_FOUND") return 404;
  if (code === "PAYLOAD_TOO_LARGE") return 413;
  if (code === "RESOURCE_BUSY") return 409;
  return 500;
}

function filePreview(meta, body) {
  const out = { ...meta };
  if (body.length <= TEXT_PREVIEW_BYTES && isProbablyText(body)) {
    out.text = body.toString("utf8");
    out.encoding = "utf8";
  } else {
    out.encoding = "binary";
  }
  return out;
}

module.exports = {
  MAX_PAD_BYTES,
  MAX_FILE_BYTES,
  MAX_FILES,
  MAX_NAME,
  TEXT_PREVIEW_BYTES,
  sanitizeFileName,
  uniqueName,
  formatBytes,
  isProbablyText,
  createStore,
  statusFor,
  filePreview,
};
