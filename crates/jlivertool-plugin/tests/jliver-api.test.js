const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { test } = require('node:test');
const { runInNewContext } = require('node:vm');

const script = readFileSync(join(__dirname, '../src/jliver-api.js'), 'utf8');

function loadApi() {
    const sockets = [];
    const timers = new Set();
    const window = { location: { search: '?ws_port=8081' } };

    class WebSocket {
        static CONNECTING = 0;
        static OPEN = 1;
        static CLOSING = 2;
        static CLOSED = 3;
        readyState = WebSocket.CONNECTING;
        sent = [];

        constructor() {
            sockets.push(this);
        }

        send(data) {
            this.sent.push(JSON.parse(data));
        }

        open() {
            this.readyState = WebSocket.OPEN;
            this.onopen();
        }

        emitEvent(type) {
            this.onmessage({ data: JSON.stringify({ type: 'Event', Event: { type } }) });
        }

        close() {
            this.readyState = WebSocket.CLOSING;
        }

        finishClose() {
            this.readyState = WebSocket.CLOSED;
            this.onclose();
        }
    }

    runInNewContext(script, {
        window, URLSearchParams, WebSocket,
        setTimeout(callback, delay) {
            const timer = { callback, delay };
            timers.add(timer);
            return timer;
        },
        clearTimeout(timer) {
            timers.delete(timer);
        }
    });

    function retryAfter(delay) {
        assert.equal(timers.size, 1);
        const [timer] = timers;
        assert.equal(timer.delay, delay);
        timers.delete(timer);
        timer.callback();
    }

    return { api: window.jliverAPI, sockets, timers, retryAfter };
}

test('snake_case and CamelCase registrations match all serialized plugin event types', () => {
    const { api, sockets: [socket] } = loadApi();
    socket.open();
    const received = [];
    for (const [channel, type] of [
        ['new_danmu', 'NewDanmu'],
        ['new_gift', 'NewGift'],
        ['new_guard', 'NewGuard'],
        ['new_superchat', 'NewSuperChat'],
        ['new_interact', 'NewInteract'],
        ['update_room', 'UpdateRoom'],
        ['update_online', 'UpdateOnline'],
        ['live_start', 'LiveStart'],
        ['live_end', 'LiveEnd']
    ]) {
        api.register(channel, event => received.push([channel, event.type]));
        api.register(type, event => received.push([type, event.type]));
        assert.deepEqual(socket.sent.at(-1), { type: 'Subscribe', channels: [channel] });
        socket.emitEvent(type);
        assert.deepEqual(received.splice(0), [[channel, type], [type, type]]);
    }
});

test('mixed-case aliases and wildcard can be unregistered independently', () => {
    const { api, sockets: [socket] } = loadApi();
    const received = [];
    const off = api.register('NEW_Gift', event => received.push(event.type));
    api.register('newGIFT', () => received.push('gift'));
    const offAll = api.register('*', event => received.push(`all:${event.type}`));
    socket.open();
    socket.emitEvent('NewGift');
    off();
    socket.emitEvent('NEWGIFT');
    socket.emitEvent('LiveStart');
    offAll();
    socket.emitEvent('new_gift');
    assert.deepEqual(received, ['NewGift', 'gift', 'all:NewGift', 'gift', 'all:NEWGIFT', 'all:LiveStart', 'gift']);
});

test('requests made during the handshake are sent once and cleaned up on reply', async () => {
    const { api, sockets: [socket], timers } = loadApi();
    const info = api.util.getServerInfo();
    assert.equal(socket.sent.length, 0);
    socket.open();
    assert.equal(socket.sent.length, 1);
    const { id, method } = socket.sent[0];
    assert.equal(method, 'getServerInfo');
    socket.onmessage({ data: JSON.stringify({ type: 'Response', id, data: 'ready' }) });
    assert.equal(await info, 'ready');
    assert.equal(timers.size, 0);
});

test('disconnects reject queued and in-flight requests without replaying them', async () => {
    const { api, sockets, timers } = loadApi();
    const queued = api.util.getServerInfo();
    api.reconnect();
    await assert.rejects(queued, /disconnected/);
    sockets[1].open();
    assert.equal(sockets[1].sent.length, 0);
    const sent = api.util.getServerInfo();
    sockets[1].finishClose();
    await assert.rejects(sent, /disconnected/);
    await assert.rejects(api.util.getServerInfo(), /not connected/);
    assert.equal(timers.size, 1);
});

test('manual reconnect retires the previous socket before its close event arrives', () => {
    const { api, sockets, timers } = loadApi();
    const [first] = sockets;
    first.open();
    const received = [];
    api.register('NewDanmu', event => received.push(event.type));
    api.reconnect();
    assert.equal(first.readyState, first.constructor.CLOSING);
    assert.equal(api.isConnected(), false);
    first.finishClose();
    assert.equal(timers.size, 0);
    const replacement = sockets[1];
    replacement.open();
    first.emitEvent('NewDanmu');
    replacement.emitEvent('NewDanmu');
    assert.deepEqual(received, ['NewDanmu']);
    assert.equal(api.isConnected(), true);
});

test('manual reconnect cancels a pending retry, even if its callback runs while connecting', () => {
    const { api, sockets, timers } = loadApi();
    sockets[0].finishClose();
    const [pending] = timers;
    api.reconnect();
    assert.equal(timers.size, 0);
    pending.callback();
    assert.equal(sockets.length, 2);
    sockets[1].open();
    assert.equal(api.isConnected(), true);
});

test('stale open and close callbacks cannot cancel or reset the active retry backoff', () => {
    const { api, sockets, retryAfter } = loadApi();
    const [first] = sockets;
    first.finishClose();
    assert.equal(api.isConnected(), false);
    retryAfter(200);
    sockets[1].finishClose();
    first.onopen();
    first.onclose();
    retryAfter(400);
    sockets[2].finishClose();
    retryAfter(800);
    sockets[3].open();
    sockets[3].finishClose();
    retryAfter(200);
    assert.equal(sockets.length, 5);
});
