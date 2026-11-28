# Vox in NovaOS

Original product and integration reference: https://github.com/example-org/sample-voice
Reference revision: `2d9c75164d35b019a1f9f520edb7e97204d61777` (prod).

The former Go adapter has been replaced with a native Rust implementation in
this crate, the nova-voxd service that the NovaOS compositor starts and talks
to over its stdin and stdout (protocol: crates/nova-voice). No Go code is
required. Right Command is the default physical dictation key.

The implementation uses the Soniox realtime WebSocket protocol:
https://soniox.com/docs/api-reference/stt/websocket-api
Configuration is followed by PCM binary frames, an empty text end-of-audio
frame, and final token responses. Authentication uses the WebSocket HTTP
Authorization header. Secrets and raw provider error payloads are not logged.

System integration uses PipeWire's pw-record capture client and Secret Service
via secret-tool. Existing application=nova-vox/provider=soniox keys are retained.

The native orb material in nova-render/src/orb.glsl is based on the four paint
palettes, harmonic contours, transparent aura and voice-driven geometry from
client/Sources/VoxClient/OrbHTML.swift at the reference revision. SVG filters
are expressed as GPU distance fields and procedural liquid displacement.
The compositor owns its lifecycle and receives RMS microphone levels from
this service; it does not synthesize microphone activity.
