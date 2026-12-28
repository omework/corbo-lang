# Selecting UTF-8 text

[Français](UTF8_STRINGS-fr.md) · [String](../../stdlib/src/string.crb)

`String` owns UTF-8 bytes in a bounded region. Configure the region at
construction. `len()` and `byte_len()` count bytes. Index zero is the first
byte and an interval excludes its end.

```corbo
let text = String::new();
text.push_str("éX");
{
    let first = text[0..2];
}
text.push_str("!");
```

The compiler resolves brackets to `range(0, 2)`. The method checks the
boundaries and narrows access over the same backing storage. `first` is
a read-restricted String with a two-byte extent. Ending it restores
access. A nested range uses offsets relative to the selected interval.

`text[0..1]` would split the two-byte encoding of é and stop the program.
Use `text.slice(0, 1)` to receive a recoverable `SliceError::NotCharBoundary`
instead. A successful `slice` carries bytes. `String.split` holds access
to the original interval while iterating. End the current piece before
advancing the iterator. Free-standing `std::text::split` and `split_bytes`
take a snapshot.

[Bounds and address tests](../../stdlib/tests/string_range.crb) ·
[Split](../../stdlib/tests/string_split.crb) · [Invalid overlap](../../stdlib/tests/negative/string_range_overlap.crb)
