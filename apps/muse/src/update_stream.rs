use std::io::{Read, Write};

pub(super) fn copy_bounded(
    reader: &mut impl Read,
    writer: &mut impl Write,
    limit: u64,
) -> Result<u64, &'static str> {
    let mut total = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = reader
            .read(&mut buffer)
            .map_err(|_| "Update download was interrupted.")?;
        if count == 0 {
            return Ok(total);
        }
        total = total.saturating_add(count as u64);
        if total > limit {
            return Err("The update download exceeded its published size limit.");
        }
        writer
            .write_all(&buffer[..count])
            .map_err(|_| "Could not write the staged update.")?;
    }
}

#[cfg(test)]
mod tests {
    use super::copy_bounded;
    use std::io::Cursor;

    #[test]
    fn exact_limit_stream_is_staged() {
        let mut reader = Cursor::new(b"abc");
        let mut staged = Vec::new();
        assert_eq!(copy_bounded(&mut reader, &mut staged, 3), Ok(3));
        assert_eq!(staged, b"abc");
    }

    #[test]
    fn oversized_stream_is_refused_before_the_extra_chunk_is_written() {
        let bytes = vec![b'a'; 64 * 1024 + 1];
        let mut reader = Cursor::new(bytes);
        let mut staged = Vec::new();
        let result = copy_bounded(&mut reader, &mut staged, 64 * 1024);
        assert_eq!(
            result,
            Err("The update download exceeded its published size limit.")
        );
        assert_eq!(staged.len(), 64 * 1024);
    }
}
