use crate::push::strip_signature;

pub struct Ident {
    pub field: String,
    pub email: String,
    pub raw: String,
}

// `header` is every header line but the author, committer and tagger ones
// with an <email>, such as a tag's name or a merged tag a mergetag header
// holds.
pub struct Object {
    pub idents: Vec<Ident>,
    pub header: Vec<u8>,
    pub message: Vec<u8>,
}

// The lines git takes as a signature's start (parse_signed_buffer).
pub const TAG_SIGNATURES: [&[u8]; 4] = [
    b"-----BEGIN PGP SIGNATURE-----",
    b"-----BEGIN PGP MESSAGE-----",
    b"-----BEGIN SSH SIGNATURE-----",
    b"-----BEGIN SIGNED MESSAGE-----",
];

// "Name <email>" as written: the email is what sits in the last <>.
fn ident(field: &str, raw: &str) -> Option<Ident> {
    let end = raw.rfind('>')?;
    let start = raw[..end].rfind('<')?;
    Some(Ident {
        field: field.to_string(),
        email: raw[start + 1..end].to_string(),
        raw: raw[..=end].to_string(),
    })
}

// A trailer line, "Key: Name <email>", as the message holds it.
fn trailer(line: &str) -> Option<Ident> {
    let (key, value) = line.split_once(": ")?;
    let mut chars = key.chars();
    if !chars.next()?.is_ascii_alphabetic() || !chars.all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return None;
    }
    let value = value.trim_end();
    let email = &value[value.rfind('<')? + 1..value.strip_suffix('>')?.len()];
    if email.is_empty() || email.contains('>') {
        return None;
    }
    Some(Ident {
        field: key.to_string(),
        email: email.to_string(),
        raw: value.to_string(),
    })
}

// Who an object names, as stored (never through a mailmap): its author,
// committer or tagger, and the trailers of its message, which is the rest
// after the headers; and its other headers. Both less the signature, whose
// base64 can spell a term by chance. Bytes are read lossily, so an odd or
// cut object gives less, not a panic.
pub fn read(raw: &[u8]) -> Object {
    let is_tag = raw.starts_with(b"object ");
    let signed = if is_tag {
        raw.to_vec()
    } else {
        strip_signature(raw)
    };
    let (headers, mut message) = match signed.windows(2).position(|w| w == b"\n\n") {
        Some(i) => (&signed[..=i], signed[i + 2..].to_vec()),
        None => (&signed[..], Vec::new()),
    };
    if is_tag {
        // git takes the last line that starts a signature as its start, so
        // a signature the message quotes stays in the message.
        let (mut at, mut cut) = (0, message.len());
        for line in message.split_inclusive(|&b| b == b'\n') {
            if TAG_SIGNATURES.iter().any(|s| line.starts_with(s)) {
                cut = at;
            }
            at += line.len();
        }
        // From there to the -----END line, only the armor and base64 lines
        // are the signature, as strip_signature has it for a merged tag: any
        // other text stays. With no -----END line it is no signature, and
        // every line stays. A dropped line leaves its line end, so each line
        // keeps its number in the stored tag.
        fn text(line: &[u8]) -> &[u8] {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            line.strip_suffix(b"\r").unwrap_or(line)
        }
        let armor = |text: &[u8], start: &[u8]| text.starts_with(start) && text.ends_with(b"-----");
        let lines = || message[cut..].split_inclusive(|&b| b == b'\n');
        let mut in_signature = lines().any(|line| armor(text(line), b"-----END "));
        let rest: Vec<u8> = lines()
            .flat_map(|line| {
                let text = text(line);
                let end = armor(text, b"-----END ");
                let dropped = in_signature
                    && (end
                        || armor(text, b"-----BEGIN ")
                        || text
                            .iter()
                            .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(b)));
                in_signature &= !end;
                if dropped { &line[text.len()..] } else { line }
            })
            .copied()
            .collect();
        message.truncate(cut);
        message.extend(rest);
    }

    let mut idents = Vec::new();
    let mut header = Vec::new();
    // A merged tag's header goes on over the lines that start with a space;
    // its tagger line stays in the header too.
    let mut in_mergetag = false;
    for raw_line in headers.split(|&b| b == b'\n') {
        let line = String::from_utf8_lossy(raw_line);
        if !line.starts_with(' ') {
            in_mergetag = line.starts_with("mergetag ");
        } else if in_mergetag
            && let Some(i) = line
                .strip_prefix(" tagger ")
                .and_then(|rest| ident("mergetag tagger", rest))
        {
            idents.push(i);
        }
        let mut named = false;
        for field in ["author", "committer", "tagger"] {
            // A line with no <email> to read stays in the header.
            if let Some(rest) = line.strip_prefix(field).and_then(|r| r.strip_prefix(' '))
                && let Some(i) = ident(field, rest)
            {
                idents.push(i);
                named = true;
            }
        }
        if !named {
            header.extend_from_slice(raw_line);
            header.push(b'\n');
        }
    }
    for line in message.split(|&b| b == b'\n') {
        idents.extend(trailer(&String::from_utf8_lossy(line)));
    }
    Object {
        idents,
        header,
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(o: &Object) -> Vec<(&str, &str)> {
        o.idents
            .iter()
            .map(|i| (i.field.as_str(), i.email.as_str()))
            .collect()
    }

    #[test]
    fn reads_headers_and_trailers() {
        let commit = b"tree 0\nauthor A <a@x.example> 1 +0000\ncommitter C <c@x.example> 1 +0000\n\nfix\n\nCo-authored-by: B <b@x.example>\nSigned-off-by: D <d@x.example>\n";
        assert_eq!(
            fields(&read(commit)),
            [
                ("author", "a@x.example"),
                ("committer", "c@x.example"),
                ("Co-authored-by", "b@x.example"),
                ("Signed-off-by", "d@x.example"),
            ]
        );
    }

    // Only inside a mergetag header: a " tagger" line elsewhere is no tag's.
    #[test]
    fn reads_a_merged_tags_tagger() {
        let commit = b"tree 0\nmergetag object 1\n type commit\n tag v1\n tagger W <w@x.example> 1 +0000\n \n v1\ncommitter C <c@x.example> 1 +0000\n\nmerge\n";
        assert_eq!(
            fields(&read(commit)),
            [
                ("mergetag tagger", "w@x.example"),
                ("committer", "c@x.example")
            ]
        );
    }

    #[test]
    fn the_message_has_no_signature_in_a_commit() {
        let commit = b"tree 0\nauthor A <a@x.example> 1 +0000\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n iQEzBAABCAAdFiEE\n -----END PGP SIGNATURE-----\n\nfix\n";
        assert_eq!(read(commit).message, b"fix\n");
    }

    #[test]
    fn the_message_has_no_signature_in_a_tag() {
        let tag = b"object 0\ntagger T <t@x.example> 1 +0000\n\nv1\n-----BEGIN SSH SIGNATURE-----\nU1NIU0lH\n-----END SSH SIGNATURE-----\n";
        assert_eq!(read(tag).message, b"v1\n\n\n\n");
    }

    // An unsigned tag whose message ends with a quoted block: its text stays.
    #[test]
    fn a_tag_keeps_the_text_after_its_last_signature_line() {
        let tag = b"object 0\ntagger T <t@x.example> 1 +0000\n\nv1\n-----BEGIN PGP SIGNATURE-----\nsee /Users/jdoe/x\nQmFzZTY0\n-----END PGP SIGNATURE-----\nmore /Users/jdoe/y\n";
        assert_eq!(
            read(tag).message,
            b"v1\n\nsee /Users/jdoe/x\n\n\nmore /Users/jdoe/y\n"
        );
    }

    // A path is all base64 letters: after the -----END line it is text.
    #[test]
    fn a_tag_keeps_a_line_after_the_signature_end() {
        let tag = b"object 0\ntagger T <t@x.example> 1 +0000\n\nv1\n-----BEGIN PGP MESSAGE-----\nhQEMA\n-----END PGP MESSAGE-----\n/Users/jdoe/x\n";
        assert_eq!(read(tag).message, b"v1\n\n\n\n/Users/jdoe/x\n");
    }

    // With no -----END line, it is no signature: every line stays.
    #[test]
    fn a_tag_keeps_every_line_after_a_start_with_no_end() {
        let tag = b"object 0\ntagger T <t@x.example> 1 +0000\n\nv1\n-----BEGIN PGP SIGNATURE-----\n/Users/jdoe\n";
        assert_eq!(
            read(tag).message,
            b"v1\n-----BEGIN PGP SIGNATURE-----\n/Users/jdoe\n"
        );
    }

    // An armor line ends with five dashes; text after them is no armor.
    #[test]
    fn a_tag_keeps_text_on_an_end_line() {
        let tag = b"object 0\ntagger T <t@x.example> 1 +0000\n\nv1\n-----BEGIN PGP SIGNATURE-----\nQmFz\n-----END PGP SIGNATURE----- /Users/jdoe/x\n";
        assert!(
            read(tag)
                .message
                .ends_with(b"-----END PGP SIGNATURE----- /Users/jdoe/x\n")
        );
    }

    #[test]
    fn a_tag_drops_a_signature_with_crlf_lines() {
        let tag = b"object 0\ntagger T <t@x.example> 1 +0000\n\nv1\r\n-----BEGIN PGP SIGNATURE-----\r\nQmFz\r\n-----END PGP SIGNATURE-----\r\n";
        assert_eq!(read(tag).message, b"v1\r\n\r\n\r\n\r\n");
    }

    // git counts an OpenPGP message block as a signature start too.
    #[test]
    fn a_pgp_message_block_starts_a_tag_signature() {
        let tag = b"object 0\ntagger T <t@x.example> 1 +0000\n\nv1\n-----BEGIN PGP SIGNATURE-----\nquoted\n-----END PGP SIGNATURE-----\n/Users/jdoe/x\n-----BEGIN PGP MESSAGE-----\nowGb\n-----END PGP MESSAGE-----\n";
        assert_eq!(
            read(tag).message,
            b"v1\n-----BEGIN PGP SIGNATURE-----\nquoted\n-----END PGP SIGNATURE-----\n/Users/jdoe/x\n\n\n\n"
        );
    }

    #[test]
    fn a_tag_keeps_a_signature_its_message_quotes() {
        let tag = b"object 0\ntagger T <t@x.example> 1 +0000\n\nv1\n-----BEGIN PGP SIGNATURE-----\nquoted\n-----END PGP SIGNATURE-----\n/Users/jdoe/x\n-----BEGIN SSH SIGNATURE-----\nU1NIU0lH\n-----END SSH SIGNATURE-----\n";
        assert_eq!(
            read(tag).message,
            b"v1\n-----BEGIN PGP SIGNATURE-----\nquoted\n-----END PGP SIGNATURE-----\n/Users/jdoe/x\n\n\n\n"
        );
    }

    #[test]
    fn a_truncated_object_does_not_panic() {
        assert_eq!(read(b"author \xff<").idents.len(), 0);
    }
}
