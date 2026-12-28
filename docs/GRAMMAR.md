# RLang Formal Grammar (EBNF)

```ebnf
program        = { NEWLINE } { top_item } EOF ;

top_item       = import_stmt
               | constant_decl
               | fn_decl
               | class_decl
               | interface_decl
               | enum_decl
               | type_alias
               | stmt ;

import_stmt    = "import" module_path [ "as" IDENT ] NEWLINE
               | "from" module_path "import" import_list NEWLINE ;
module_path    = IDENT { "." IDENT } ;
import_list    = IDENT { "," IDENT } ;

constant_decl  = "constant" IDENT [ ":" type_expr ] "=" expr NEWLINE ;

type_alias     = "type" IDENT [ type_params ] "=" type_expr NEWLINE ;

fn_decl        = [ "async" ] [ "static" ] [ "override" ] [ visibility ]
                 "make" IDENT [ type_params ] "(" [ param_list ] ")"
                 [ "->" type_expr ] block ;
param_list     = param { "," param } ;
param          = IDENT [ ":" type_expr ] [ "=" expr ] ;

class_decl     = [ "abstract" ] "class" IDENT [ type_params ]
                 [ "extends" type_expr ]
                 [ "implements" type_expr { "," type_expr } ]
                 ":" NEWLINE INDENT { class_member } DEDENT ;
class_member   = fn_decl | field_decl | NEWLINE ;
field_decl     = [ visibility ] IDENT [ ":" type_expr ] [ "=" expr ] NEWLINE ;

interface_decl = "interface" IDENT [ type_params ] ":" NEWLINE INDENT { iface_member } DEDENT ;
iface_member   = [ "async" ] "make" IDENT "(" [ param_list ] ")" [ "->" type_expr ] NEWLINE ;

enum_decl      = "enum" IDENT [ type_params ] ":" NEWLINE INDENT { enum_variant } DEDENT ;
enum_variant   = IDENT [ "(" [ type_list ] ")" ] NEWLINE ;

block          = ":" NEWLINE INDENT { stmt } DEDENT ;

stmt           = say_stmt
               | if_stmt
               | while_stmt
               | repeat_stmt
               | for_stmt
               | match_stmt
               | try_stmt
               | return_stmt
               | throw_stmt
               | unsafe_stmt
               | "break" NEWLINE
               | "continue" NEWLINE
               | var_or_assign_stmt
               | expr NEWLINE ;

say_stmt       = "say" expr NEWLINE ;
return_stmt    = "return" [ expr ] NEWLINE ;
throw_stmt     = "throw" expr NEWLINE ;
unsafe_stmt    = "unsafe" block ;

if_stmt        = "if" expr block { "elif" expr block } [ "else" block ] ;
while_stmt     = "while" expr block ;
repeat_stmt    = "repeat" expr block ;
for_stmt       = "for" IDENT "in" expr block ;

match_stmt     = "match" expr ":" NEWLINE INDENT { case_arm } DEDENT ;
case_arm       = "case" pattern block ;
pattern        = "_" | literal | IDENT [ "(" [ pattern { "," pattern } ] ")" ] ;

try_stmt       = "try" block [ "catch" [ IDENT ] block ] [ "finally" block ] ;

var_or_assign_stmt = IDENT ":" type_expr "=" expr NEWLINE
                   | lvalue assign_op expr NEWLINE ;
assign_op      = "=" | "+=" | "-=" | "*=" | "/=" | "%=" ;

expr           = lambda_expr | or_expr ;
lambda_expr    = "fn" "(" [ param_list ] ")" "=>" expr ;
or_expr        = and_expr { "or" and_expr } ;
and_expr       = not_expr { "and" not_expr } ;
not_expr       = "not" not_expr | cmp_expr ;
cmp_expr       = add_expr { cmp_op add_expr } ;
cmp_op         = "==" | "!=" | "<" | "<=" | ">" | ">=" | "is" | "in" ;
add_expr       = mul_expr { ( "+" | "-" ) mul_expr } ;
mul_expr       = unary_expr { ( "*" | "/" | "%" ) unary_expr } ;
unary_expr     = ( "-" | "+" | "await" ) unary_expr | postfix_expr ;
postfix_expr   = primary { call_suffix | member_suffix | index_suffix } ;
call_suffix    = "(" [ arg_list ] ")" ;
arg_list       = arg { "," arg } ;
arg            = [ IDENT ":" ] expr ;
member_suffix  = ( "." | "?." ) IDENT ;
index_suffix   = "[" expr [ ":" expr ] "]" ;

primary        = INT | FLOAT | TEXT | CHAR | "true" | "false" | "nothing"
               | "ask" expr
               | IDENT [ "<" type_list ">" ]
               | "(" expr { "," expr } ")"
               | "[" [ expr { "," expr } ] "]"
               | "{" [ map_entry { "," map_entry } ] "}"
               | "#{" [ expr { "," expr } ] "}" ;
map_entry      = expr ":" expr ;
```
