# Test data

Real certificate chains as the servers sent them on 2026-12-02 (public data), each with the root
it ended at in Alpine's ca-certificates bundle: th.wikipedia.org, www.microsoft.com, github.com.
Used by certtests.rs at a fixed time; they expire, which the tests do not mind.

`rfc8448.txt`: every labelled octet string of RFC 8448 (Example Handshake Traces for TLS 1.3), 538 of them, as
`section | step | label | hex`, taken out of https://www.rfc-editor.org/rfc/rfc8448.txt (SHA-256 6564d1376d1ec744fc7a9993da15ebc1b9be361908b166091f47ef605c537fba,
downloaded 2026-12-17) by `tools/rfc8448.py` (`python -I tools/rfc8448.py rfc8448.txt testdata/rfc8448.txt`); each is
checked to be as long as the RFC says. A step of the same name the second time is `#2`. Read by src/rfc8448tests.rs.
