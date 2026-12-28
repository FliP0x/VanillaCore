use bytes::BytesMut;
use vs_net::nbt::{Compound, Nbt};
use vs_net::{Reader, Writer, frame};

#[test]
fn numbers() {
    let ints = [0, 1, 127, 128, 25565, 2097151, i32::MAX, -1, i32::MIN];
    let positions = [(0, 0, 0), (-1, -64, -1), (29_999_999, 319, -29_999_999)];
    let mut w = Writer::new();
    ints.iter().for_each(|i| _ = w.varint(*i));
    w.varlong(i64::MIN).varlong(-1);
    positions.iter().for_each(|p| _ = w.pos(p.0, p.1, p.2));
    let mut r = Reader::new(&w.0);
    ints.iter().for_each(|i| assert_eq!(r.varint().unwrap(), *i));
    assert_eq!((r.varlong().unwrap(), r.varlong().unwrap()), (i64::MIN, -1));
    positions.iter().for_each(|p| assert_eq!(r.pos().unwrap(), *p));
    assert!(r.is_empty());
}

#[test]
fn velocity() {
    for v in [[0.0; 3], [0.1, -0.5, 0.9], [3.9, -3.9, 0.0], [120.0, -4.0, 77.5]] {
        let mut w = Writer::new();
        w.lp_vec3(v);
        let back = Reader::new(&w.0).lp_vec3().unwrap();
        let size = v.iter().fold(1.0f64, |a, c| a.max(c.abs())).ceil();
        assert!(v.iter().zip(back).all(|(a, b)| (a - b).abs() <= size / 30000.0), "{v:?} {back:?}");
    }
}

#[test]
fn tags() {
    let tag: Nbt = Compound::new()
        .with("text", "čaj \0 😀")
        .with("list", vec![Nbt::Int(1), Nbt::from("mixed")])
        .with("empty", Vec::<Nbt>::new())
        .with("longs", vec![1i64, -1])
        .with("nested", Compound::new().with("yes", true))
        .into();
    let mut w = Writer::new();
    tag.write(&mut w);
    tag.write_file(&mut w);
    let mut r = Reader::new(&w.0);
    assert_eq!(Nbt::read(&mut r).unwrap().unwrap(), tag);
    assert_eq!(Nbt::read_file(&mut r).unwrap(), tag);
    assert!(r.is_empty());
}

#[test]
fn frames() {
    let big: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    for threshold in [None, Some(256)] {
        let packets = [&b"hi"[..], &[7; 5000], &big];
        let wire: Vec<u8> = packets.iter().flat_map(|p| frame::encode(p, threshold)).collect();
        let (mut input, mut got) = (BytesMut::new(), Vec::new());
        // Arrives in pieces, as it does from a socket.
        for part in wire.chunks(1000) {
            input.extend_from_slice(part);
            while let Some(p) = frame::decode(&mut input, threshold.is_some()).unwrap() {
                got.push(p.to_vec());
            }
        }
        assert_eq!(got, packets);
    }
}

#[test]
fn hostile_input_is_refused() {
    // A list that claims two billion entries, and a small packet that unpacks beyond its stated size.
    assert!(Nbt::read(&mut Reader::new(&[9, 1, 0x7F, 0xFF, 0xFF, 0xFF])).is_err());
    let honest = frame::encode(&[0; 5000], Some(1));
    let mut lie = honest.to_vec();
    lie[1..3].copy_from_slice(&[0x81, 0x01]);
    lie[0] = honest[0];
    assert!(honest[0] < 0x80, "one-byte length expected");
    assert!(frame::decode(&mut BytesMut::from(&lie[..]), true).is_err());
}
