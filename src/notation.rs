//! Standard Algebraic Notation (SAN): writing moves and parsing them back.

use crate::position::{Kind, Move, Position, file_of, parse_square, rank_of};

/// SAN for a legal move, including check (+) and mate (#) suffixes.
pub fn to_san(pos: &Position, m: Move) -> String {
    let piece = pos.piece_at(m.from).expect("move must start on a piece");
    let mut s = String::new();

    if pos.is_castling(m) {
        s.push_str(if file_of(m.to) == 6 { "O-O" } else { "O-O-O" });
    } else {
        let capture = pos.is_capture(m);
        if piece.kind == Kind::Pawn {
            if capture {
                s.push((b'a' + file_of(m.from)) as char);
            }
        } else {
            s.push(piece.kind.letter());
            // Disambiguate against other pieces of the same kind that can reach the same square.
            let rivals: Vec<Move> = pos
                .legal_moves()
                .into_iter()
                .filter(|o| o.to == m.to && o.from != m.from && pos.piece_at(o.from) == Some(piece))
                .collect();
            if !rivals.is_empty() {
                let file_unique = rivals.iter().all(|o| file_of(o.from) != file_of(m.from));
                let rank_unique = rivals.iter().all(|o| rank_of(o.from) != rank_of(m.from));
                if file_unique {
                    s.push((b'a' + file_of(m.from)) as char);
                } else if rank_unique {
                    s.push((b'1' + rank_of(m.from)) as char);
                } else {
                    s.push((b'a' + file_of(m.from)) as char);
                    s.push((b'1' + rank_of(m.from)) as char);
                }
            }
        }
        if capture {
            s.push('x');
        }
        s.push((b'a' + file_of(m.to)) as char);
        s.push((b'1' + rank_of(m.to)) as char);
        if let Some(k) = m.promotion {
            s.push('=');
            s.push(k.letter());
        }
    }

    let mut next = *pos;
    next.make_move(m);
    if next.in_check() {
        s.push(if next.legal_moves().is_empty() { '#' } else { '+' });
    }
    s
}

/// Parse a move written in SAN (lenient: accepts 0-0, missing '=', extra
/// disambiguation, annotations like "!?") or in UCI form ("e2e4", "e7e8q").
pub fn parse_move(pos: &Position, token: &str) -> Result<Move, String> {
    let original = token;
    let token = token.trim().trim_end_matches(|c| "+#!?".contains(c));
    if token.is_empty() {
        return Err("empty move".into());
    }
    let legal = pos.legal_moves();
    let pick = |candidates: Vec<Move>| -> Result<Move, String> {
        match candidates.len() {
            0 => Err(format!("illegal move '{original}'")),
            1 => Ok(candidates[0]),
            _ => Err(format!("ambiguous move '{original}'")),
        }
    };

    // Castling.
    let castle = token.replace('0', "O");
    if castle == "O-O" || castle == "O-O-O" {
        let target_file = if castle == "O-O" { 6 } else { 2 };
        return pick(
            legal.iter().copied().filter(|&m| pos.is_castling(m) && file_of(m.to) == target_file).collect(),
        );
    }

    // UCI (coordinate) form.
    if token.len() == 4 || token.len() == 5 {
        if let (Some(from), Some(to)) = (parse_square(&token[0..2]), token.get(2..4).and_then(parse_square)) {
            let promo = token[4..].chars().next().and_then(Kind::from_letter);
            if token.len() == 4 || promo.is_some() {
                return pick(
                    legal
                        .iter()
                        .copied()
                        .filter(|m| m.from == from && m.to == to && m.promotion == promo)
                        .collect(),
                );
            }
        }
    }

    // SAN.
    let mut chars: Vec<char> = token.chars().filter(|c| !matches!(c, 'x' | 'X' | ':' | '-' | '=')).collect();
    let mut promotion = None;
    if chars.len() >= 3 {
        let last = chars[chars.len() - 1];
        let before = chars[chars.len() - 2];
        if before.is_ascii_digit() && last.is_ascii_alphabetic() {
            promotion = Some(Kind::from_letter(last).ok_or_else(|| format!("bad promotion in '{original}'"))?);
            chars.pop();
        }
    }
    let kind = match chars.first() {
        Some(&c) if "NBRQK".contains(c) => {
            chars.remove(0);
            Kind::from_letter(c).unwrap()
        }
        _ => Kind::Pawn,
    };
    if chars.len() < 2 {
        return Err(format!("cannot read move '{original}'"));
    }
    let target: String = chars[chars.len() - 2..].iter().collect();
    let to = parse_square(&target).ok_or_else(|| format!("cannot read move '{original}'"))?;
    let mut from_file = None;
    let mut from_rank = None;
    for &c in &chars[..chars.len() - 2] {
        match c {
            'a'..='h' => from_file = Some(c as u8 - b'a'),
            '1'..='8' => from_rank = Some(c as u8 - b'1'),
            _ => return Err(format!("cannot read move '{original}'")),
        }
    }

    let matches = |m: &Move, promo: Option<Kind>| {
        m.to == to
            && pos.piece_at(m.from).is_some_and(|p| p.kind == kind)
            && from_file.is_none_or(|f| file_of(m.from) == f)
            && from_rank.is_none_or(|r| rank_of(m.from) == r)
            && m.promotion == promo
    };
    let found: Vec<Move> = legal.iter().copied().filter(|m| matches(m, promotion)).collect();
    if found.is_empty() && promotion.is_none() {
        // A promotion written without its piece ("e8"): assume a queen.
        let queen: Vec<Move> = legal.iter().copied().filter(|m| matches(m, Some(Kind::Queen))).collect();
        if !queen.is_empty() {
            return pick(queen);
        }
    }
    pick(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::position::START_FEN;

    fn pos(fen: &str) -> Position {
        Position::from_fen(fen).unwrap()
    }

    /// Every legal move's SAN must parse back to the same move.
    fn round_trip(fen: &str) {
        let p = pos(fen);
        for m in p.legal_moves() {
            let san = to_san(&p, m);
            assert_eq!(parse_move(&p, &san), Ok(m), "SAN {san} in {fen}");
            assert_eq!(parse_move(&p, &m.uci()), Ok(m), "UCI {} in {fen}", m.uci());
        }
    }

    #[test]
    fn san_round_trips() {
        round_trip(START_FEN);
        round_trip("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1");
        round_trip("r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1");
        round_trip("rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8");
    }

    #[test]
    fn san_details() {
        let p = pos(START_FEN);
        assert_eq!(to_san(&p, parse_move(&p, "g1f3").unwrap()), "Nf3");

        // Rooks on a1 and h1 both reaching d1 → file disambiguation.
        let p = pos("4k3/8/8/8/8/8/4K3/R6R w - - 0 1");
        assert_eq!(to_san(&p, parse_move(&p, "a1d1").unwrap()), "Rad1");
        assert_eq!(parse_move(&p, "Rd1"), Err("ambiguous move 'Rd1'".into()));

        // Rooks on a1 and a5 reaching a3 → rank disambiguation.
        let p = pos("4k3/8/8/R7/8/8/8/R3K3 w - - 0 1");
        assert_eq!(to_san(&p, parse_move(&p, "a1a3").unwrap()), "R1a3");

        // Queens on a1, a4 and d1 all reaching d4 → full square disambiguation.
        let p = pos("6k1/8/8/8/Q7/8/7K/Q2Q4 w - - 0 1");
        assert_eq!(to_san(&p, parse_move(&p, "a1d4").unwrap()), "Qa1d4");

        // Promotion with mate.
        let p = pos("7k/4P3/7K/8/8/8/8/8 w - - 0 1");
        assert_eq!(to_san(&p, parse_move(&p, "e7e8q").unwrap()), "e8=Q#");
        assert_eq!(parse_move(&p, "e8Q"), parse_move(&p, "e7e8q"));
        assert_eq!(parse_move(&p, "e8"), parse_move(&p, "e7e8q"));

        // Castling and en passant.
        let p = pos("r3k2r/8/8/3pP3/8/8/8/R3K2R w KQkq d6 0 1");
        assert_eq!(to_san(&p, parse_move(&p, "0-0").unwrap()), "O-O");
        assert_eq!(to_san(&p, parse_move(&p, "O-O-O").unwrap()), "O-O-O");
        assert_eq!(to_san(&p, parse_move(&p, "e5d6").unwrap()), "exd6");

        assert!(parse_move(&pos(START_FEN), "e5").is_err());
        assert!(parse_move(&pos(START_FEN), "Ke2").is_err());
    }
}
