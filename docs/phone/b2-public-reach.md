# The phone away from home: a tunnel's public end (`reach`)

2026-11-23. How Navision Connect reaches the computer from a cellular network with nothing installed on the phone.

## Why it is safe to forward bytes

The phone knows the computer only by the SHA-256 of its TLS certificate's SubjectPublicKeyInfo, pinned at pairing
(`nova-phone::transport`): TLS 1.3, full handshake, fixed ALPN, the server name `navision-connect.invalid` — never a
name, a CA or an address. An endpoint is a hint; a wrong one leads only to a peer that cannot show the key. So any
relay that copies bytes between the phone and the computer's listener sees ciphertext and can neither read nor forge
anything. The owner's limits on unadmitted connections (`b2-relay.md`) still apply to everything that comes through.

## The layout

```
phone ──TCP──▶ public host :47811 ──(systemd socket + systemd-socket-proxyd)──▶ 127.0.0.1:47812 on the public host
                                                                                   │ ssh -R, opened BY the computer
computer: ssh client ◀─────────────────────────────────────────────────────────────┘
          └──▶ 192.0.2.36:47811 (the owner's listener, nova-phoned --relay, TLS ends in nova-agentd)
```

The computer dials out, so no port of the house is opened and NAT or CGNAT does not matter. Connections reach the
listener from the computer's own address, which the relay's scope check («only the user's own networks») accepts
unchanged.

### On the public host

- A system user with no shell; its one key in `authorized_keys` may only hold one remote forward:
  `restrict,port-forwarding,permitlisten="127.0.0.1:47812",command="/usr/sbin/nologin" ssh-ed25519 …`.
  sshd's own configuration is not changed (no `GatewayPorts`).
- `navision-connect-proxy.socket` (`ListenStream=47811`) and `navision-connect-proxy.service`
  (`systemd-socket-proxyd --connections-max=64 127.0.0.1:47812`, `DynamicUser=yes`, read-only system).

### On the computer

- A key of its own (`~/.ssh/navision-tunnel`) and the host's pinned key (`~/.ssh/navision-tunnel.known_hosts`).
- A user unit `navision-connect-tunnel.service`: `ssh -N -T … -o ExitOnForwardFailure=yes -o ServerAliveInterval=15
  -o ServerAliveCountMax=3 -R 127.0.0.1:47812:<listened address>:47811 <user>@<host>`, `Restart=always`.
- `~/.config/nova/phone.json` names the public end: `{"listen": ["192.0.2.36:47811"], "reach": ["<host>:47811"]}`.

## `reach` in the access file

`nova_phone_access::access::Settings::reach` — `host:port` strings, written by hand. They are not listened on; a
pairing code carries them after the listened addresses (`Settings::endpoints`), each once, a reach keeping its place
before a surplus listened address, one the code cannot carry left out. Switching access off in Settings keeps them
(the file stays with an empty `listen`); with no reaches it is removed as before. Access off offers nothing.

## The phone

Navision Connect races a computer's endpoints (`nova-phone-core/src/race.rs`, Happy Eyeballs, RFC 8305): the endpoint
that worked last starts at once, the next joins after 1.5 s or as soon as one before it failed, the first to complete
the handshake with the declared key wins. Leaving the house costs about 1.5 s on the first connection, not the 10 s
connect timeout of the house's address. A phone paired before its computer had a reach must be paired again: the
endpoints are learned only from the pairing code.
