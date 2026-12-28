// 脚本那个线程的开头和收信：先把能往外连的东西都拿掉。
for (const name of ('fetch XMLHttpRequest WebSocket WebSocketStream WebTransport EventSource importScripts indexedDB caches Worker ' +
    'SharedWorker BroadcastChannel Notification FileReaderSync').split(' ')) {
    Object.defineProperty(self, name, { value: undefined, configurable: false, writable: false });
}
{
    const answer = self.postMessage.bind(self);
    self.onmessage = ({ data: message }) => answer(message.open ? open(message.open) : placed(message.place));
    Object.defineProperty(self, 'postMessage', { value: undefined, configurable: false, writable: false });
}
