// Rustvel Channels: listen for broadcast events in the browser.
//
//   const channels = new Channels();                          // connects to /broadcasting on this site
//   echo.channel("news").listen("Headline", (data) => ...);
//   echo.private("orders.42").listen("OrderShipped", (order) => ...);
//   echo.join("rooms.1")
//     .here((members) => ...)
//     .joining((member) => ...)
//     .leaving((member) => ...)
//     .listenForWhisper("typing", (data) => ...);
//   echo.join("rooms.1").whisper("typing", { name: "Param" });
//   echo.leave("rooms.1");
//
// It reconnects on its own and joins its channels again. Works as a plain <script> or an ES module import.

(function (root) {
  "use strict";

  class Channel {
    constructor(echo, name) {
      this.echo = echo;
      this.name = name;
      this.listeners = {};
    }

    listen(event, callback) {
      (this.listeners[event] ||= []).push(callback);
      return this;
    }

    stopListening(event) {
      delete this.listeners[event];
      return this;
    }

    error(callback) {
      return this.listen("subscription_error", callback);
    }

    emit(event, data) {
      (this.listeners[event] || []).forEach((callback) => callback(data));
    }
  }

  class PrivateChannel extends Channel {
    whisper(event, data) {
      this.echo.send({ whisper: event, channel: this.name, data });
      return this;
    }

    listenForWhisper(event, callback) {
      return this.listen("client-" + event, callback);
    }
  }

  class PresenceChannel extends PrivateChannel {
    constructor(echo, name) {
      super(echo, name);
      this.members = [];
      this.listen("subscribed", (data) => {
        this.members = (data && data.members) || [];
        this.emit("here", this.members);
      });
      this.listen("member_added", (member) => {
        this.members.push(member);
        this.emit("joining", member);
      });
      this.listen("member_removed", (member) => {
        const key = JSON.stringify(member);
        this.members = this.members.filter((m) => JSON.stringify(m) !== key);
        this.emit("leaving", member);
      });
    }

    here(callback) {
      return this.listen("here", callback);
    }

    joining(callback) {
      return this.listen("joining", callback);
    }

    leaving(callback) {
      return this.listen("leaving", callback);
    }
  }

  class Channels {
    constructor(options = {}) {
      const scheme = location.protocol === "https:" ? "wss" : "ws";
      this.url = options.url || `${scheme}://${location.host}${options.path || "/broadcasting"}`;
      this.channels = {};
      this.queue = [];
      this.retry = 500;
      this.connect();
    }

    connect() {
      this.socket = new WebSocket(this.url);
      this.socket.onopen = () => {
        this.retry = 500;
        Object.keys(this.channels).forEach((name) => this.socket.send(JSON.stringify({ subscribe: name })));
        this.queue.splice(0).forEach((message) => this.socket.send(message));
        this.ping = setInterval(() => this.send({ ping: true }), 30000);
      };
      this.socket.onmessage = (message) => {
        let payload;
        try {
          payload = JSON.parse(message.data);
        } catch {
          return;
        }
        const channel = this.channels[payload.channel];
        if (channel) channel.emit(payload.event, payload.data);
      };
      this.socket.onclose = () => {
        clearInterval(this.ping);
        if (this.closed) return;
        setTimeout(() => this.connect(), this.retry);
        this.retry = Math.min(this.retry * 2, 10000);
      };
    }

    send(message) {
      const text = JSON.stringify(message);
      if (this.socket.readyState === WebSocket.OPEN) this.socket.send(text);
      else if (!message.ping) this.queue.push(text);
    }

    subscribe(name, Kind) {
      if (!this.channels[name]) {
        this.channels[name] = new Kind(this, name);
        this.send({ subscribe: name });
      }
      return this.channels[name];
    }

    channel(name) {
      return this.subscribe(name, Channel);
    }

    private(name) {
      return this.subscribe("private-" + name, PrivateChannel);
    }

    join(name) {
      return this.subscribe("presence-" + name, PresenceChannel);
    }

    leave(name) {
      ["", "private-", "presence-"].forEach((prefix) => {
        if (this.channels[prefix + name]) {
          this.send({ unsubscribe: prefix + name });
          delete this.channels[prefix + name];
        }
      });
    }

    disconnect() {
      this.closed = true;
      this.socket.close();
    }
  }

  if (typeof module === "object" && module.exports) module.exports = Channels;
  else root.Channels = Channels;
})(typeof self !== "undefined" ? self : this);
