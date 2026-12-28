use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Type {
    Integer,
    Decimal,
    Number, // Supertype of Integer and Decimal
    Boolean,
    Text,
    Char,
    Nothing,
    List(Box<Type>),
    Tuple(Vec<Type>),
    Map(Box<Type>, Box<Type>),
    Set(Box<Type>),
    Optional(Box<Type>),
    Function { params: Vec<Type>, ret: Box<Type> },
    Class { name: String, type_args: Vec<Type> },
    Interface { name: String, type_args: Vec<Type> },
    Enum { name: String, type_args: Vec<Type> },
    Module(String),
    GenericParam(String),
    Any,
    ErrorType, // Runtime Error object (`catch error:`)
    Unknown,   // Error recovery placeholder
}

impl Type {
    pub fn is_numeric(&self) -> bool {
        matches!(self, Type::Integer | Type::Decimal | Type::Number)
    }

    pub fn is_heap_ref(&self) -> bool {
        matches!(
            self,
            Type::Text
                | Type::List(_)
                | Type::Tuple(_)
                | Type::Map(_, _)
                | Type::Set(_)
                | Type::Function { .. }
                | Type::Class { .. }
                | Type::Interface { .. }
                | Type::Enum { .. }
                | Type::Any
                | Type::ErrorType
                | Type::Optional(_)
        )
    }

    /// Check if `source` can be assigned/passed where `target` is expected.
    pub fn is_assignable_to(&self, target: &Type) -> bool {
        if self == &Type::Unknown || target == &Type::Unknown {
            return true;
        }
        if target == &Type::Any || self == &Type::Any {
            return true;
        }
        if self == target {
            return true;
        }
        match (self, target) {
            (Type::Integer, Type::Number) | (Type::Decimal, Type::Number) => true,
            (Type::Integer, Type::Decimal) => false, // explicit conversion required except Number param
            (Type::Nothing, Type::Optional(_)) => true,
            (Type::Optional(inner), Type::Optional(target)) => inner.is_assignable_to(target),
            (inner, Type::Optional(t_inner)) => inner.is_assignable_to(t_inner),
            (Type::List(a), Type::List(b)) => a.as_ref() == &Type::Unknown || a.is_assignable_to(b),
            (Type::Set(a), Type::Set(b)) => a.as_ref() == &Type::Unknown || a.is_assignable_to(b),
            (Type::Map(k1, v1), Type::Map(k2, v2)) => {
                (k1.as_ref() == &Type::Unknown || k1.is_assignable_to(k2))
                    && (v1.as_ref() == &Type::Unknown || v1.is_assignable_to(v2))
            }
            (Type::Tuple(a), Type::Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.is_assignable_to(y))
            }
            (
                Type::Function {
                    params: p1,
                    ret: r1,
                },
                Type::Function {
                    params: p2,
                    ret: r2,
                },
            ) => {
                p1.len() == p2.len()
                    && p1.iter().zip(p2.iter()).all(|(a, b)| b.is_assignable_to(a))
                    && r1.is_assignable_to(r2)
            }
            (
                Type::Class {
                    name: n1,
                    type_args: a1,
                },
                Type::Class {
                    name: n2,
                    type_args: a2,
                },
            ) => {
                n1 == n2
                    && a1.len() == a2.len()
                    && a1.iter().zip(a2.iter()).all(|(x, y)| x.is_assignable_to(y))
            }
            (Type::GenericParam(_), _) | (_, Type::GenericParam(_)) => true,
            _ => false,
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Integer => write!(f, "integer"),
            Type::Decimal => write!(f, "decimal"),
            Type::Number => write!(f, "number"),
            Type::Boolean => write!(f, "boolean"),
            Type::Text => write!(f, "text"),
            Type::Char => write!(f, "char"),
            Type::Nothing => write!(f, "nothing"),
            Type::List(t) => write!(f, "list<{}>", t),
            Type::Tuple(ts) => {
                let parts: Vec<String> = ts.iter().map(|t| t.to_string()).collect();
                write!(f, "({})", parts.join(", "))
            }
            Type::Map(k, v) => write!(f, "map<{}, {}>", k, v),
            Type::Set(t) => write!(f, "set<{}>", t),
            Type::Optional(t) => write!(f, "{}?", t),
            Type::Function { params, ret } => {
                let ps: Vec<String> = params.iter().map(|t| t.to_string()).collect();
                write!(f, "fn({}) -> {}", ps.join(", "), ret)
            }
            Type::Class { name, type_args }
            | Type::Interface { name, type_args }
            | Type::Enum { name, type_args } => {
                if type_args.is_empty() {
                    write!(f, "{}", name)
                } else {
                    let args: Vec<String> = type_args.iter().map(|t| t.to_string()).collect();
                    write!(f, "{}<{}>", name, args.join(", "))
                }
            }
            Type::Module(m) => write!(f, "module({})", m),
            Type::GenericParam(p) => write!(f, "{}", p),
            Type::Any => write!(f, "any"),
            Type::ErrorType => write!(f, "Error"),
            Type::Unknown => write!(f, "unknown"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optionals_preserve_widening_but_never_erase_nullability() {
        let integer = Type::Optional(Box::new(Type::Integer));
        let number = Type::Optional(Box::new(Type::Number));
        assert!(integer.is_assignable_to(&number));
        assert!(!number.is_assignable_to(&integer));
        assert!(!integer.is_assignable_to(&Type::Number));
        assert!(Type::Nothing.is_assignable_to(&integer));
    }
}
