package com.xgrass.chat.cua;

/**
 * Typed privileged-control channel used by the Shizuku UserService.
 * Requests are JSON objects with a fixed op and never carry an arbitrary
 * shell command, clipboard payload or remote host.
 */
interface IPrivilegedControl {
    String execute(String requestJson);
    void disconnect();
}
