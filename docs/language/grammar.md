# Grammar

The formal EBNF of Seam. `NL` denotes a statement-ending line break, `;`, or
the position immediately before `}`. Uppercase names (`INT`, `FLOAT`,
`STRING`, `TIME`, `SELECTOR`, `REL`, `LOCAL`, `COMMAND`, `RAW`, `RAWBLOCK`,
`NBT`) are lexical tokens ([Lexical Structure](lexical.md)).

```ebnf
program     = [ "namespace" ident NL ] { "import" STRING NL } { item } ;
item        = entity | function | extern_fn | global | constant | enum
            | entry | handler | sweep ;

handler     = "on" ident "." ident [ filter | CRITERION ] [ "at" "this" ] [ "cost" "<=" INT ] block
            | "on" "trigger" ident [ "(" ident ":" "int" ")" ] [ "at" "this" ]
              [ "cost" "<=" INT ] block ;
filter      = ( "of" | "by" ) ident | resource | "#" resource
            | "advancement" resource [ RAW ] ;
sweep       = "sweep" "every" TIME [ "grace" TIME ] NL ;

enum        = "enum" ident "{" variant { "," variant } [ "," ] "}" ;
variant     = ident [ "=" [ "-" ] INT ] ;

entity      = "entity" ident [ ":" parent ] "{" { member } "}" ;
parent      = ident | resource ;
member      = field NL | "invariant" expr NL | change_hdl | function ;
field       = "score" ident [ ":" ( "int" | "bool" | ident ) ] [ "in" STRING ] [ "=" expr ]
            | "tag" ident [ "in" STRING ]
            | "nbt" ident ":" type [ "=" expr ] ;
change_hdl  = "on" "change" ident [ "at" "this" ] [ "cost" "<=" INT ] block ;

function    = [ "async" ] "fn" ident "(" [ param { "," param } ] ")"
              [ "->" type ] [ "when" expr ] [ row ]
              { clause | "poll" "every" TIME } block ;
extern_fn   = "extern" "fn" FUNCTION_ID "(" ")"
              [ "->" "int" ] [ row ] [ "cost" "<=" INT ] NL ;
param       = ident ":" type ;
row         = [ "as" ident ] [ "at" [ "this" ] ] [ "in" resource ] ;
clause      = "requires" expr | "ensures" expr | "assume" expr
            | "cost" "<=" INT ;

global      = ( "score" ident [ ":" type ] [ "in" STRING ] | "nbt" ident ":" type )
              [ "=" rhs ] NL ;
constant    = "const" ident [ ":" type ] "=" expr NL ;
entry       = ( "tick" | "load" ) block | "every" TIME block ;

block       = "{" { stmt } "}" ;
stmt        = ( "score" | "nbt" | "const" ) ident [ ":" type ] "=" rhs NL
            | "let" ident "=" expr NL
            | place assign_op rhs NL
            | [ "const" ] "if" expr block { "else" "if" expr block } [ "else" block ]
            | "match" expr "{" arm { arm } "}"
            | "if" "let" ident "=" expr [ "at" ident ] block
              { "else" "if" expr block } [ "else" block ]
            | "for" ident "in" expr [ "at" ident ] block
            | [ "const" ] "for" ident "in" expr ".." expr block
            | "while" expr block
            | "at" "this" block
            | "positioned" coord coord coord block
            | "in" resource block
            | "summon" ident ( block | NL )
            | "attach" ident ( block | NL )
            | "detach" ident NL
            | "break" NL | "continue" NL
            | "swap" "(" place "," place ")" NL
            | "anchored" ( "eyes" | "feet" ) block
            | "return" [ rhs ] NL
            | "await" TIME NL
            | "await" "until" expr NL
            | "await" call NL
            | ( "start" | "cancel" ) call NL
            | COMMAND NL
            | RAW NL | RAWBLOCK NL
            | expr NL ;
arm         = pattern { "," pattern } "=>" block ;
pattern     = "_" | ident [ "." ident ] | [ "-" ] INT [ ".." [ "-" ] INT ] ;
assign_op   = "=" | "+=" | "-=" | "*=" | "/=" | "%=" ;
rhs         = expr | ( "result" | "success" ) "of" COMMAND ;
place       = ident | "this" "." ident | ident "." ident ;

expr        = [ "dyn" ] or_expr ;
or_expr     = and_expr { "||" and_expr } ;
and_expr    = cmp_expr { "&&" cmp_expr } ;
cmp_expr    = add_expr [ cmp_op add_expr ] ;
cmp_op      = "==" | "!=" | "<" | "<=" | ">" | ">=" ;
add_expr    = mul_expr { ( "+" | "-" ) mul_expr } ;
mul_expr    = unary { ( "*" | "/" | "%" ) unary } ;
unary       = ( "-" | "!" ) unary | postfix ;
postfix     = primary { "." ident [ args ] | "[" expr "]" | args } ;
args        = "(" [ expr { "," expr } ] ")" ;
call        = postfix ;
primary     = INT | FLOAT | STRING | "true" | "false" | "this" | ident
            | FUNCTION_ID | selector | "(" expr ")" | "old" "(" expr ")" ;

selector    = SELECTOR [ "[" [ sel_arg { "," sel_arg } ] "]" ] ;
sel_arg     = ident
            | "!" ident
            | ident cmp_op add_expr
            | add_expr cmp_op ident cmp_op add_expr
            | sel_key "=" sel_value ;
CRITERION   = (* one run of adjacent tokens, only after the event `stat`: `minecraft.custom:minecraft.jump`, `deathCount` *) ;
FUNCTION_ID = (* [ "#" ] one run of adjacent characters [a-z0-9_.-/:] holding a `:`, a resource location: `bs.raycast:run`, `#ns:x`;
                 as a `primary` only right before `(` *) ;
sel_key     = ident | "tag" | "nbt" ;
sel_value   = add_expr | resource | STRING | "!" sel_value | NBT ;

type        = "int" | "float" | "bool" | "string" | ident ;
resource    = ident [ ":" ident { "/" ident } ] ;
coord       = REL | LOCAL | [ "-" ] ( INT | FLOAT ) ;
```
