//! The interop vectors (the phone companion plan, §5: "one fixture file of Noise handshakes and
//! transport frames, made by snow, read by the PWA's code, and the reverse"):
//! `crates/kaava-ipc/fixtures/noise_vectors.json`, every byte made by snow with fixed keys, for
//! pairing (`XXpsk3`, the typed code and the QR) and connecting (`IK`), X25519 and P-256.
//!
//! - This test makes them again and holds the file to them, byte for byte, and has snow's responder
//!   read the file's initiator messages and frames.
//! - `apps/phone/src/channel/noise.test.ts` has the PWA's WebCrypto initiator, given the same keys,
//!   write the same messages and frames byte for byte, and read the responder's. Fixed keys make
//!   every byte determined, so equal bytes are the reverse direction too: what the PWA writes is
//!   what snow reads here.
//!
//! `KAAVA_WRITE_VECTORS=1 cargo test -p kaava-bridge --test noise_vectors` writes the file.
use kaava_bridge::noise::{self, Header, Kind, Mode, Transport};
use kaava_ipc::Suite;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../kaava-ipc/fixtures/noise_vectors.json");

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn key(fill: u8) -> Vec<u8> {
    // Valid for both curves: below P-256's order, and any 32 bytes are an X25519 key.
    let mut k = vec![fill; 32];
    k[0] = 0x0f;
    k
}

/// A long message, for a message in several frames: `count` bytes cycling through `a`..`z`.
fn long(count: usize) -> String {
    (0..count).map(|i| (b'a' + (i % 26) as u8) as char).collect()
}

fn case(kind: Kind, suite: Suite, mode: Option<Mode>) -> Value {
    let header = Header { kind, suite, mode };
    let (is, ie, rs, re) = (key(0x11), key(0x22), key(0x33), key(0x44));
    let public = |k: &[u8]| noise::public(suite, k).unwrap();
    let (secret, psk) = match mode {
        Some(Mode::Code) => (json!("ABCDEFGHJK"), Some(noise::psk(b"ABCDEFGHJK", Mode::Code))),
        Some(Mode::Qr) => (json!(hex(&[0xa5; 16])), Some(noise::psk(&[0xa5; 16], Mode::Qr))),
        None => (Value::Null, None),
    };
    let prologue = header.prologue();
    let mut rb = snow::Builder::new(header.params()).prologue(&prologue).unwrap().local_private_key(&rs).unwrap().fixed_ephemeral_key_for_testing_only(&re);
    if let Some(p) = &psk {
        rb = rb.psk(3, p).unwrap();
    }
    let mut r = rb.build_responder().unwrap();
    let rs_pub = public(&rs);
    let mut i = noise::initiator(&header, &is, (kind == Kind::Connect).then_some(&rs_pub[..]), psk.as_deref(), Some(&ie)).unwrap();
    let mut messages = Vec::new();
    let name = json!({ "name": "iPhone · Safari" }).to_string();
    let payloads: Vec<(&str, Vec<u8>)> = match kind {
        Kind::Pair => vec![("initiator", vec![]), ("responder", vec![]), ("initiator", name.into_bytes())],
        Kind::Connect => vec![("initiator", vec![]), ("responder", vec![])],
    };
    for (from, payload) in payloads {
        let (w, rd) = if from == "initiator" { (&mut i, &mut r) } else { (&mut r, &mut i) };
        let m = noise::write(w, &payload).unwrap();
        assert_eq!(noise::read(rd, &m).unwrap(), payload);
        messages.push(json!({ "from": from, "payload": hex(&payload), "bytes": hex(&m) }));
    }
    let h = i.get_handshake_hash().to_vec();
    assert_eq!(h, r.get_handshake_hash());
    let sas = noise::sas(&h);
    let (mut ti, mut tr) = (Transport::new(i).unwrap(), Transport::new(r).unwrap());
    let mut transport = Vec::new();
    for (from, text) in [
        ("initiator", r#"{"type":"hello_phone","v":1,"app_version":"0.0.1"}"#.to_owned()),
        ("responder", r#"{"type":"welcome_phone","v":1,"pc_name":"DESK","features":[],"transport":"tailscale","pc":"awake"}"#.to_owned()),
        ("initiator", String::new()),
        ("responder", long(70_000)),
        ("initiator", long(1_100)),
    ] {
        let (w, rd) = if from == "initiator" { (&mut ti, &mut tr) } else { (&mut tr, &mut ti) };
        let frames = w.seal(text.as_bytes()).unwrap();
        let mut got = None;
        for f in &frames {
            got = rd.open(f).unwrap();
        }
        assert_eq!(got.unwrap(), text.as_bytes());
        let text = if text.len() > 2_000 { json!({ "long": text.len() }) } else { json!(text) };
        // A long message's frames by their SHA-256 only (the file stays small); the others whole.
        let frames: Vec<Value> = frames.iter().map(|f| if f.len() > 4096 { json!({ "len": f.len(), "sha256": hex(&Sha256::digest(f)) }) } else { json!(hex(f)) }).collect();
        transport.push(json!({ "from": from, "text": text, "frames": frames }));
    }
    let header_bytes = header.bytes();
    json!({
        "protocol": header.params().name,
        "header": hex(&header_bytes),
        "prologue": hex(&prologue),
        "mode": match mode { Some(Mode::Code) => "code", Some(Mode::Qr) => "qr", None => "connect" },
        "secret": secret,
        "psk": psk.map(|p| hex(&p[..])),
        "initiator": { "static": hex(&is), "static_public": hex(&public(&is)), "ephemeral": hex(&ie), "ephemeral_public": hex(&public(&ie)) },
        "responder": { "static": hex(&rs), "static_public": hex(&rs_pub), "ephemeral": hex(&re), "ephemeral_public": hex(&public(&re)) },
        "messages": messages,
        "handshake_hash": hex(&h),
        "sas": sas,
        "transport": transport,
    })
}

fn vectors() -> Value {
    let mut cases = Vec::new();
    for suite in Suite::ALL {
        cases.push(case(Kind::Pair, suite, Some(Mode::Code)));
        cases.push(case(Kind::Pair, suite, Some(Mode::Qr)));
        cases.push(case(Kind::Connect, suite, None));
    }
    json!({
        "about": "Made by snow (crates/kaava-bridge/tests/noise_vectors.rs) with fixed keys; read by the PWA (apps/phone/src/channel/noise.test.ts). Hex throughout. A frame over 4 KiB is given by its length and SHA-256; 'long' is a message of that many bytes cycling a..z.",
        "long_alphabet": "abcdefghijklmnopqrstuvwxyz",
        "cases": cases,
    })
}

#[test]
fn snow_makes_exactly_the_fixture_file() {
    let made = vectors();
    if std::env::var_os("KAAVA_WRITE_VECTORS").is_some() {
        std::fs::write(FILE, serde_json::to_string_pretty(&made).unwrap() + "\n").unwrap();
    }
    let file: Value = serde_json::from_str(&std::fs::read_to_string(FILE).expect("the vectors file")).unwrap();
    assert_eq!(file, made, "the vectors file is not what snow makes (KAAVA_WRITE_VECTORS=1 writes it)");
    assert_eq!(file["cases"].as_array().unwrap().len(), 6);
}

#[test]
fn snows_responder_reads_the_files_initiator_messages_and_frames() {
    let file: Value = serde_json::from_str(&std::fs::read_to_string(FILE).unwrap()).unwrap();
    for c in file["cases"].as_array().unwrap() {
        let (header, rest) = Header::parse(&[unhex(c["header"].as_str().unwrap()), vec![0]].concat()).map(|(h, r)| (h, r.len())).unwrap();
        assert_eq!(rest, 1);
        let psk: Option<[u8; 32]> = c["psk"].as_str().map(|p| unhex(p).try_into().unwrap());
        // The responder with the file's fixed ephemeral, so its messages and keys are the file's.
        let (prologue, rs, re) = (header.prologue(), unhex(c["responder"]["static"].as_str().unwrap()), unhex(c["responder"]["ephemeral"].as_str().unwrap()));
        let mut rb = snow::Builder::new(header.params()).prologue(&prologue).unwrap().local_private_key(&rs).unwrap().fixed_ephemeral_key_for_testing_only(&re);
        if let Some(p) = psk.as_ref() {
            rb = rb.psk(3, p).unwrap();
        }
        let mut r = rb.build_responder().unwrap();
        for m in c["messages"].as_array().unwrap() {
            if m["from"] == "initiator" {
                assert_eq!(hex(&noise::read(&mut r, &unhex(m["bytes"].as_str().unwrap())).unwrap()), m["payload"].as_str().unwrap(), "{}", c["protocol"]);
            } else {
                assert_eq!(hex(&noise::write(&mut r, &[]).unwrap()), m["bytes"].as_str().unwrap(), "{}", c["protocol"]);
            }
        }
        assert_eq!(hex(r.get_handshake_hash()), c["handshake_hash"].as_str().unwrap());
        assert_eq!(noise::sas(r.get_handshake_hash()), c["sas"].as_str().unwrap());
        let mut t = Transport::new(r).unwrap();
        for m in c["transport"].as_array().unwrap() {
            if m["from"] != "initiator" {
                // Keep the responder's nonce in step: it sealed these.
                let text = if let Some(n) = m["text"]["long"].as_u64() { long(n as usize) } else { m["text"].as_str().unwrap().to_owned() };
                t.seal(text.as_bytes()).unwrap();
                continue;
            }
            let mut got = None;
            for f in m["frames"].as_array().unwrap() {
                let f = f.as_str().map(unhex).expect("initiator frames are short enough to be whole");
                got = t.open(&f).unwrap();
            }
            let want = if let Some(n) = m["text"]["long"].as_u64() { long(n as usize) } else { m["text"].as_str().unwrap().to_owned() };
            assert_eq!(String::from_utf8(got.unwrap()).unwrap(), want);
        }
    }
}
