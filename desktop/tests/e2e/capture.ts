import { writeFileSync } from "node:fs";

function block(type: number, body: Buffer): Buffer {
  const length = 12 + body.length;
  const start = Buffer.alloc(8);
  start.writeUInt32LE(type, 0);
  start.writeUInt32LE(length, 4);
  const end = Buffer.alloc(4);
  end.writeUInt32LE(length, 0);
  return Buffer.concat([start, body, end]);
}

function packet(data: Buffer, second: number): Buffer {
  const time = 1_800_000_000_000_000n + BigInt(second) * 1_000_000n;
  const head = Buffer.alloc(20);
  head.writeUInt32LE(Number(time >> 32n), 4);
  head.writeUInt32LE(Number(time & 0xffffffffn), 8);
  head.writeUInt32LE(data.length, 12);
  head.writeUInt32LE(data.length, 16);
  const padded = Buffer.concat([data, Buffer.alloc((4 - (data.length % 4)) % 4)]);
  return block(6, Buffer.concat([head, padded]));
}

function udp(port: number, payload: Buffer): Buffer {
  const header = Buffer.from(
    "0000000000010000000000020800450000000000000040110000c0000201c6336402",
    "hex",
  );
  header.writeUInt16BE(28 + payload.length, 16);
  const ports = Buffer.alloc(8);
  ports.writeUInt16BE(50_000, 0);
  ports.writeUInt16BE(port, 2);
  ports.writeUInt16BE(8 + payload.length, 4);
  return Buffer.concat([header, ports, payload]);
}

/** Writes a small pcapng file: a name lookup, and something else. */
export function writeCapture(path: string) {
  const section = Buffer.from("4d3c2b1a01000000ffffffffffffffff", "hex");
  const adapter = Buffer.from("0100000000000000", "hex");
  const question = Buffer.from("123401000001000000000000076578616d706c6503636f6d0000010001", "hex");
  const blocks = [
    block(0x0a0d0d0a, section),
    block(1, Buffer.concat([adapter, Buffer.from("0200040054657374", "hex"), Buffer.alloc(4)])),
    packet(udp(53, question), 0),
    packet(udp(9_999, Buffer.from("other")), 1),
  ];
  writeFileSync(path, Buffer.concat(blocks));
}
