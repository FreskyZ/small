
// try to implement minimal yaml without
// - multi document (--- and ...)
// - directives (%)
// - anchors and aliases (& and *)
// - tag syntax (! and !!)
// - non string mapping keys (?)
// - nested flow nodes (quoted string, [] seq, {} map)
// - flow nodes to span multiple lines
// - multiple line string literal indential indicator (numbers after | and >) and chomp indicator (- and + after | and >)
//
// remaining
// - basic map and seq structure
// - strings don't need quote marks
// - type inference on unquoted value
// - indention based syntax
// - keep comments in round trip

// remaining syntax
// - document = map
// - map = inline-map | multiline-map
//   # do not allow complex structure in inline-map
// - inline-map = '{' (inline-scalar ':' inline-scalar (',' inline-scalar ':' inline-scalar)* ','?)? '}'
// - multiline-map = (STARTOFFILE | NEWLINE moreINDENT) inline-scalar ':' value (NEWLINE moreINDENT inline-scalar ':' value)*
// - value = map | seq | scalar
// - seq = inline-seq | multiline-seq
//   # do not allow complex structure in inline-seq
// - inline-seq = '[' (inline-scalar (',' inline-scalar)* ','?)? ']'
// - multiline-seq = NEWLINE moreINDENT '-' value (NEWLINE moreINDENT '-' value)*
// - scalar = inline-scalar | multiline-scalar
//   # all of these ANY don't include NEWLINE
//   # not quoted inline scalar should not start with '"|>:,{[ etc. ambiguous characters
// - inline-scalar = ANY* | ('\'' ANY* '\'') | ('"' ANY* '"')
//   # keep this to allow normal parser to provide same result
// - multiline-scalar = ('|-' | '>-') NEWLINE moreINDENT ANY* ((NEWLINE sameINDENT) ANY*)*

// to give new line and indention meaning in syntax, you need NEWLINE token and INDENT token, they need to be respected in all rules
// it seems that generic WHITESPACE token is not needed? I'd like to accept - and : without following space to represent seq and map
// pure comment line is allowed anywhere, trailing comment can after TODO?

// additionally, yaml divide stage into representation, serialization and presentation, representation is the scalar,
// sequence and map values, serialization include scalar canonical form, key order and anchors, presentation include node styles,
// I do not like the restriction, as an application, I want to restrict key order and explicitly specify node styles

// oh yaml supports really many escapes in escaped format, very traditional style, try remove most of them similar to rust and fff-lang's design

// example file
// # comment here
// name: session name
// # comment here
// user[1]: # comment here
//   content:
//   # comment here
//   - kind: text # comment here
//     value: >-
//       something very long
//       and span cross lines
//   - kind: tool-result
//     value: |-
//       something very long
//       and span cross lines and may include : inside
//       - and may starts with - at the beginning
// # comment here
// request:
//   # comment here
//   tools: [inline, seq, only, support, scalar] # comment here
//   model: 'still allow quoted string in case you need any characters not printable, like \t\r\n\x20 or \u0010ffff'

// original libyaml only have 5 event types after remove those features
// SCALAR, SEQUENCE-START, SEQUENCE-END, MAPPING-START, MAPPING-END, comments are removed as spec required
