# Security policy

Report vulnerabilities privately to the owner with versions, impact and a minimal synthetic example. If GitHub private reporting is unavailable, request a private channel without posting sensitive details.

RLang is an experimental native compiler. Generated programs run with your permissions and can use files, processes and network connections. Use trusted projects and local registries. Run unfamiliar code only in an isolated environment. Do not assume compiler checks or reference counting guarantee memory safety.

Package verification compares SHA-256 checksums against local metadata. It cannot establish the publisher's identity. Do not publish a directory containing secrets, private files or generated binaries. The local registry copies project files. Use a separate directory for the registry.

The debugger uses a local TCP connection. Use it on a trusted machine. The basic web module supports plain HTTP only. Do not transmit credentials using it.
