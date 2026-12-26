use std::fmt;

// The header field that names someone, printed as git spells it. A merged
// tag's tagger is in the commit's mergetag header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Author,
    Committer,
    Tagger,
    MergedTagger,
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Field::Author => "author",
            Field::Committer => "committer",
            Field::Tagger => "tagger",
            Field::MergedTagger => "mergetag tagger",
        })
    }
}

pub struct Ident {
    pub field: Field,
    pub email: String,
    pub raw: String,
}

// `tag_names` is the name a tag was made with, or that of each merged tag.
// `header` is every other header line but the author, committer and tagger ones
// with an <email>, such as a merged tag a mergetag header holds.
pub struct Object {
    pub idents: Vec<Ident>,
    pub tag_names: Vec<String>,
    pub header: Vec<u8>,
    pub message: Vec<u8>,
}

// The lines git takes as a signature's start (parse_signed_buffer).
const SIGNATURE_STARTS: [&[u8]; 4] = [
    b"-----BEGIN PGP SIGNATURE-----",
    b"-----BEGIN PGP MESSAGE-----",
    b"-----BEGIN SSH SIGNATURE-----",
    b"-----BEGIN SIGNED MESSAGE-----",
];

// "Name <email>" as written: the email is what sits in the last <>.
fn ident(field: Field, raw: &str) -> Option<Ident> {
    let end = raw.rfind('>')?;
    let start = raw[..end].rfind('<')?;
    Some(Ident {
        field,
        email: raw[start + 1..end].to_string(),
        raw: raw[..=end].to_string(),
    })
}

// An object's header lines, and its message: the rest after the blank line.
fn split(object: &[u8]) -> (&[u8], &[u8]) {
    match object.windows(2).position(|w| w == b"\n\n") {
        Some(i) => (&object[..=i], &object[i + 2..]),
        None => (object, &[]),
    }
}

// Each line with its line end.
fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.split_inclusive(|&b| b == b'\n')
}

fn text(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

fn is_base64(text: &[u8]) -> bool {
    text.iter()
        .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(b))
}

// A tag's message less its signature. git takes the last line that starts a
// signature as its start, so a signature the message quotes stays. From there
// to the -----END line, only the armor and base64 lines are the signature: any
// other text stays. With no -----END line it is no signature, and every line
// stays. A dropped line leaves its line end, so each line keeps its number in
// the stored tag.
fn unsigned(message: &[u8]) -> Vec<u8> {
    let (mut at, mut start) = (0, message.len());
    for line in lines(message) {
        if SIGNATURE_STARTS.iter().any(|s| line.starts_with(s)) {
            start = at;
        }
        at += line.len();
    }
    let (before, signature) = message.split_at(start);
    let armor = |text: &[u8], start: &[u8]| text.starts_with(start) && text.ends_with(b"-----");
    let mut in_signature = lines(signature).any(|line| armor(text(line), b"-----END "));
    let mut out = before.to_vec();
    for line in lines(signature) {
        let text = text(line);
        let end = armor(text, b"-----END ");
        let dropped = in_signature && (end || armor(text, b"-----BEGIN ") || is_base64(text));
        in_signature &= !end;
        out.extend_from_slice(if dropped { &line[text.len()..] } else { line });
    }
    out
}

// Who an object's headers name, as stored (never through a mailmap): its
// author, committer or tagger; its other headers; and its message, which is
// the rest after them, trailers included. All less the signature, whose
// base64 can spell a term by chance. Bytes are read lossily, so an odd or
// cut object gives less, not a panic.
pub fn read(raw: &[u8]) -> Object {
    let is_tag = raw.starts_with(b"object ");
    let (headers, message) = split(raw);
    let header_lines: Vec<&[u8]> = lines(headers).collect();
    let mut idents = Vec::new();
    let mut tag_names = Vec::new();
    let mut header = Vec::new();
    // A header goes on over the lines that start with a space.
    for field in header_lines.chunk_by(|_, next| next.starts_with(b" ")) {
        let [first, more @ ..] = field else { continue };
        let line = String::from_utf8_lossy(first);
        let (name, value) = line.split_once(' ').unwrap_or_default();
        match name {
            // All of it is the signature, so it needs no -----END line; a line
            // that is no base64, such as a Comment: one, stays.
            "gpgsig" | "gpgsig-sha256" => {
                let kept = more.iter().filter(|l| !is_base64(text(&l[1..])));
                header.extend(kept.copied().flatten());
            }
            // The merged tag, whole, each line after the first behind a space.
            // Its tagger line stays in the header too.
            "mergetag" => {
                let mut tag = value.as_bytes().to_vec();
                tag.extend(more.iter().flat_map(|l| &l[1..]));
                let (tag_headers, tag_message) = split(&tag);
                for l in lines(tag_headers) {
                    let line = String::from_utf8_lossy(l);
                    match line.strip_prefix("tag ") {
                        Some(name) => tag_names.push(name.trim_end().to_string()),
                        None => header.extend(l),
                    }
                    let tagger = line.strip_prefix("tagger ");
                    idents.extend(tagger.and_then(|t| ident(Field::MergedTagger, t)));
                }
                header.extend(unsigned(tag_message));
            }
            "tag" if is_tag => {
                tag_names.push(value.trim_end().to_string());
                header.extend(more.iter().copied().flatten());
            }
            _ => {
                let named = [Field::Author, Field::Committer, Field::Tagger]
                    .into_iter()
                    .find(|f| f.to_string() == name)
                    .and_then(|f| ident(f, value));
                // A line with no <email> to read stays in the header.
                let kept = if named.is_some() { more } else { field };
                header.extend(kept.iter().copied().flatten());
                idents.extend(named);
            }
        }
    }
    Object {
        idents,
        tag_names,
        header,
        message: if is_tag {
            unsigned(message)
        } else {
            message.to_vec()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(o: &Object) -> Vec<(Field, &str)> {
        o.idents
            .iter()
            .map(|i| (i.field, i.email.as_str()))
            .collect()
    }

    #[test]
    fn reads_the_headers_and_no_line_of_the_message() {
        let commit = b"tree 0\nauthor A <a@x.example> 1 +0000\ncommitter C <c@x.example> 1 +0000\n\nfix\n\nCo-authored-by: B <b@x.example>\ncommitter: D <d@x.example>\n";
        assert_eq!(
            fields(&read(commit)),
            [
                (Field::Author, "a@x.example"),
                (Field::Committer, "c@x.example")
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
                (Field::MergedTagger, "w@x.example"),
                (Field::Committer, "c@x.example")
            ]
        );
    }

    // As in a commit's or tag's own message.
    #[test]
    fn a_line_of_a_merged_tags_message_is_no_header_field() {
        let commit = b"tree 0\nmergetag object 1\n type commit\n tag v1\n tagger W <w@x.example> 1 +0000\n \n tagger M <m@x.example>\n\nmerge\n";
        assert_eq!(
            fields(&read(commit)),
            [(Field::MergedTagger, "w@x.example")]
        );
    }

    #[test]
    fn the_message_has_no_signature_in_a_commit() {
        let commit = b"tree 0\nauthor A <a@x.example> 1 +0000\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n iQEzBAABCAAdFiEE\n -----END PGP SIGNATURE-----\n\nfix\n";
        assert_eq!(read(commit).message, b"fix\n");
    }

    #[test]
    fn the_header_keeps_a_line_of_a_signature_that_is_no_base64() {
        let commit = b"tree 0\ngpgsig -----BEGIN PGP SIGNATURE-----\n Comment: kept zebra\n iQEzBAAB+/=\n -----END PGP SIGNATURE-----\nauthor A\n\nmsg gpgsig body\n";
        assert_eq!(
            read(commit).header,
            b"tree 0\n Comment: kept zebra\n -----END PGP SIGNATURE-----\nauthor A\n"
        );
    }

    #[test]
    fn the_header_has_no_signature_of_a_merged_tag() {
        let commit = b"tree 0\nmergetag object 1\n tag v1\n tagger W <w@x.example> 1 +0000\n \n v1 zebra\n -----BEGIN PGP SIGNATURE-----\n \n iQEzBAAB+/=\n -----END PGP SIGNATURE-----\nauthor A\n\nmsg\n";
        assert_eq!(
            read(commit).header,
            b"tree 0\nobject 1\ntagger W <w@x.example> 1 +0000\nv1 zebra\n\n\n\n\nauthor A\n"
        );
    }

    #[test]
    fn the_header_keeps_a_signature_a_merged_tag_quotes() {
        let commit = b"tree 0\nmergetag object 1\n tag v1\n \n v1\n -----BEGIN PGP SIGNATURE-----\n /Users/jdoe/x\n -----END PGP SIGNATURE-----\n -----BEGIN PGP SIGNATURE-----\n iQEzBAAB+/=\n -----END PGP SIGNATURE-----\n\nmsg\n";
        assert_eq!(
            read(commit).header,
            b"tree 0\nobject 1\nv1\n-----BEGIN PGP SIGNATURE-----\n/Users/jdoe/x\n-----END PGP SIGNATURE-----\n\n\n\n"
        );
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
        let commit = b"tree 0\nauthor A <a@x.example> 1 +0000\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n iQEz\n -----END PGP SIGNATURE-----\nmergetag object 1\n tagger W <w@x.example> 1 +0000\n \n v1\n -----BEGIN PGP SIGNATURE-----\n iQEz\n -----END PGP SIGNATURE-----\n\nmsg\n";
        for start in 0..commit.len() {
            for end in start..=commit.len() {
                read(&commit[start..end]);
            }
        }
    }
}
