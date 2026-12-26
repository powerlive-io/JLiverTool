// JLiverTool Plugin API Script
// This script is served by the HTTP server and provides the jliverAPI to plugins

(function() {
    'use strict';

    // Get WebSocket port from URL parameters
    const urlParams = new URLSearchParams(window.location.search);
    const wsPort = urlParams.get('ws_port');

    if (!wsPort) {
        console.error('JLiverTool: No WebSocket port provided');
        return;
    }

    // WebSocket connection
    const INITIAL_RECONNECT_DELAY = 200;
    const MAX_RECONNECT_DELAY = 3000;
    let ws = null;
    let reconnectTimer = null;
    let reconnectDelay = INITIAL_RECONNECT_DELAY;
    let requestId = 0;
    const pendingRequests = new Map();
    const eventCallbacks = new Map();

    // Serialized event types omit the underscores in PluginEvent::channel().
    const channelAliases = new Map([
        'new_danmu', 'new_gift', 'new_guard', 'new_superchat', 'new_interact',
        'update_room', 'update_online', 'live_start', 'live_end'
    ].map(channel => [channel.replace(/_/g, ''), channel]));

    function normalizeChannel(channel) {
        const lower = channel.toLowerCase();
        return channelAliases.get(lower) || lower;
    }

    // Connect to WebSocket server
    function connect() {
        if (ws && (ws.readyState === WebSocket.CONNECTING || ws.readyState === WebSocket.OPEN)) {
            return;
        }

        const socket = new WebSocket(`ws://127.0.0.1:${wsPort}`);
        ws = socket;

        socket.onopen = function() {
            if (ws !== socket) return;
            console.log('JLiverTool: Connected to plugin server');
            reconnectDelay = INITIAL_RECONNECT_DELAY;
            // Inline plugins can make requests before the handshake completes.
            for (const pending of pendingRequests.values()) {
                if (pending.message) {
                    socket.send(pending.message);
                    pending.message = null;
                }
            }
        };

        socket.onmessage = function(event) {
            if (ws !== socket) return;
            try {
                const msg = JSON.parse(event.data);
                handleMessage(msg);
            } catch (e) {
                console.error('JLiverTool: Failed to parse message', e);
            }
        };

        socket.onclose = function() {
            if (ws !== socket) return;
            ws = null;
            rejectPendingRequests();
            console.log('JLiverTool: Disconnected from plugin server');
            scheduleReconnect();
        };

        socket.onerror = function(error) {
            if (ws !== socket) return;
            console.error('JLiverTool: WebSocket error', error);
        };
    }

    function scheduleReconnect() {
        if (reconnectTimer !== null) return;
        const timer = setTimeout(function() {
            if (reconnectTimer !== timer) return;
            reconnectTimer = null;
            connect();
        }, reconnectDelay);
        reconnectTimer = timer;
        reconnectDelay = Math.min(reconnectDelay * 2, MAX_RECONNECT_DELAY);
    }

    function handleMessage(msg) {
        switch (msg.type) {
            case 'Welcome':
                console.log('JLiverTool: Server welcome, port:', msg.port);
                break;

            case 'Event':
                // Dispatch event to registered callbacks
                const eventType = normalizeChannel(msg.Event.type);
                const callbacks = eventCallbacks.get(eventType) || [];
                const allCallbacks = eventCallbacks.get('*') || [];

                [...callbacks, ...allCallbacks].forEach(cb => {
                    try {
                        cb(msg.Event);
                    } catch (e) {
                        console.error('JLiverTool: Event callback error', e);
                    }
                });
                break;

            case 'Response':
            case 'Error': {
                const pending = pendingRequests.get(msg.id);
                if (pending) {
                    pendingRequests.delete(msg.id);
                    clearTimeout(pending.timer);
                    if (msg.type === 'Response') pending.resolve(msg.data);
                    else pending.reject(new Error(msg.message));
                } else if (!msg.id && msg.type === 'Error') {
                    console.error('JLiverTool: Server error', msg.message);
                }
                break;
            }
        }
    }

    function sendMessage(msg) {
        if (ws && ws.readyState === WebSocket.OPEN) {
            ws.send(JSON.stringify(msg));
        } else {
            console.warn('JLiverTool: WebSocket not connected');
        }
    }

    function rejectPendingRequests() {
        // Never replay a request (e.g. openUrl) on a replacement connection.
        for (const pending of pendingRequests.values()) {
            clearTimeout(pending.timer);
            pending.reject(new Error('WebSocket disconnected'));
        }
        pendingRequests.clear();
    }

    function request(method, params) {
        return new Promise((resolve, reject) => {
            if (!ws || (ws.readyState !== WebSocket.OPEN && ws.readyState !== WebSocket.CONNECTING)) {
                reject(new Error('WebSocket not connected'));
                return;
            }
            const id = String(++requestId);
            const message = JSON.stringify({ type: 'Request', id, method, params: params || {} });
            const connected = ws.readyState === WebSocket.OPEN;
            if (connected) ws.send(message);
            const timer = setTimeout(() => {
                pendingRequests.delete(id);
                reject(new Error('Request timeout'));
            }, 30000);
            pendingRequests.set(id, { resolve, reject, timer, message: connected ? null : message });
        });
    }

    // Public API
    window.jliverAPI = {
        // Register event callback
        // Accept channel names (new_gift) or serialized event types (NewGift).
        // Use '*' to receive all events
        register: function(channel, callback) {
            const name = normalizeChannel(channel);
            if (!eventCallbacks.has(name)) {
                eventCallbacks.set(name, []);
            }
            eventCallbacks.get(name).push(callback);

            // Subscribe on server
            sendMessage({
                type: 'Subscribe',
                channels: [name]
            });

            // Return unregister function
            return function unregister() {
                const callbacks = eventCallbacks.get(name);
                if (callbacks) {
                    const idx = callbacks.indexOf(callback);
                    if (idx >= 0) {
                        callbacks.splice(idx, 1);
                    }
                }
            };
        },

        // Utility functions
        util: {
            openUrl: function(url) {
                return request('openUrl', { url: url });
            },
            getServerInfo: function() {
                return request('getServerInfo', {});
            }
        },

        // Connection status
        isConnected: function() {
            return ws?.readyState === WebSocket.OPEN;
        },

        // Reconnect manually
        reconnect: function() {
            reconnectDelay = INITIAL_RECONNECT_DELAY;
            if (reconnectTimer !== null) {
                clearTimeout(reconnectTimer);
                reconnectTimer = null;
            }
            // Retire the old socket before close() can trigger its handlers.
            const previous = ws;
            ws = null;
            rejectPendingRequests();
            previous?.close();
            connect();
        }
    };

    // Start connection
    connect();

    console.log('JLiverTool Plugin API loaded');
})();
