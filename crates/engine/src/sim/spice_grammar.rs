// Port of KiCad 10.0.8 eeschema/sim/spice_grammar.h.

use super::peg::{Matched, Node, ParseError, Peg};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    ModelUnit,
    ModelName,
    DotModelAko,
    DotModelCpl,
    DotModel,
    DotModelType,
    Param,
    ParamValue,
    DotSubckt,
    DotSubcktPinName,
    DotSubcktParams,
    DotInclude,
    DotIncludePathWithoutQuotes,
    DotIncludePathWithoutApostrophes,
    DotIncludePath,
    UnknownLine,
}

type P<'a> = Peg<'a, Rule>;

const NEWLINE: &str = "expected newline";
const SEP: &str = "expected token separator (one or more whitespace, parenthesis, '=', ',', or line continuation)";
const MODEL_NAME: &str = "expected model name";
const DOT_MODEL_TYPE: &str = "expected model type";
const SUBCKT_BODY: &str = "expected (possibly empty) sequence of Spice lines followed by an .ends line";
const SPICE_UNIT: &str = "expected Spice directive, item, subcircuit definitions, or empty or commented-out line";

fn seq(p: &mut P, rule: impl FnOnce(&mut P) -> Matched) -> Matched {
    p.attempt(rule)
}

fn garbage(p: &mut P) -> Matched {
    p.plus(|p| p.one(b" \t=(),"))
}

fn leaders(p: &mut P) -> Matched {
    p.plus(|p| p.one(b" \t"))
}

fn trailers(p: &mut P) -> Matched {
    p.plus(|p| p.one(b" \t\x0b\x0c"))
}

fn garbage_or_eolf(p: &mut P) -> Matched {
    Ok(p.attempt(garbage)? || p.eolf()?)
}

fn eolf_comment_start(p: &mut P) -> Matched {
    Ok(p.one(b";$")? || p.string("//")?)
}

fn eolf_comment(p: &mut P) -> Matched {
    seq(p, |p| Ok(eolf_comment_start(p)? && p.until(|p| p.eolf())?))
}

fn comment_line(p: &mut P) -> Matched {
    seq(p, |p| Ok(p.opt(garbage)? && p.one(b"*")? && p.until(|p| p.eolf())?))
}

fn eolf_or_comment(p: &mut P) -> Matched {
    Ok(p.attempt(|p| p.eolf())? || p.attempt(eolf_comment)?)
}

fn newline(p: &mut P) -> Matched {
    seq(p, |p| Ok(eolf_or_comment(p)? && p.not_at(|p| p.one(b"+"))?))
}

fn backslash_continuation(p: &mut P) -> Matched {
    seq(p, |p| Ok(p.string("\\\\")? && p.opt(trailers)? && p.eolf()?))
}

fn comment_backslash_continuation(p: &mut P) -> Matched {
    seq(p, |p| {
        Ok(eolf_comment_start(p)?
            && p.star(|p| {
                seq(p, |p| {
                    Ok(p.not_at(|p| p.eolf())?
                        && p.not_at(|p| seq(p, |p| Ok(p.string("\\\\")? && p.opt(trailers)? && p.eolf()?)))?
                        && p.any()?)
                })
            })?
            && p.string("\\\\")?
            && p.opt(trailers)?
            && p.eolf()?)
    })
}

fn plus_continuation(p: &mut P) -> Matched {
    seq(p, |p| Ok(eolf_or_comment(p)? && p.star(comment_line)? && p.opt(leaders)? && p.one(b"+")?))
}

fn continuation(p: &mut P) -> Matched {
    seq(p, |p| {
        Ok(p.opt(garbage)?
            && (p.attempt(backslash_continuation)? || p.attempt(comment_backslash_continuation)? || p.attempt(plus_continuation)?)
            && p.opt(garbage)?)
    })
}

fn sep(p: &mut P) -> Matched {
    Ok(p.attempt(|p| p.plus(continuation))? || p.attempt(garbage)?)
}

fn not_garbage_or_eolf_plus(p: &mut P) -> Matched {
    p.plus(|p| seq(p, |p| Ok(p.not_at(garbage_or_eolf)? && p.any()?)))
}

fn model_name(p: &mut P) -> Matched {
    p.node(Rule::ModelName, not_garbage_or_eolf_plus)
}

fn dot_model_type(p: &mut P) -> Matched {
    p.node(Rule::DotModelType, |p| {
        let vdmos = |p: &mut P| seq(p, |p| Ok(p.istring("vdmos")? && sep(p)? && (p.istring("nchan")? || p.istring("pchan")?)));
        Ok(p.attempt(vdmos)? || not_garbage_or_eolf_plus(p)?)
    })
}

fn vector_expr(p: &mut P) -> Matched {
    seq(p, |p| Ok(p.one(b"[")? && p.star(|p| p.not_one(b"]"))? && p.one(b"]")?))
}

fn braced_expr(p: &mut P) -> Matched {
    seq(p, |p| {
        if !p.one(b"{")? {
            return Ok(false);
        }
        let mut depth = 1usize;
        while depth > 0 {
            if p.one(b"{")? {
                depth += 1;
            } else if p.one(b"}")? {
                depth -= 1;
            } else if !p.any()? {
                return Ok(false);
            }
        }
        Ok(true)
    })
}

fn token_start(p: &mut P) -> Matched {
    seq(p, |p| {
        Ok(p.opt(|p| p.one(b"+-"))?
            && p.opt(|p| {
                seq(p, |p| Ok(p.star(|p| Ok(p.digit()? || p.one(b".")?))? && p.one(b"eE")? && p.opt(|p| p.one(b"+-"))?))
            })?)
    })
}

fn token_char(p: &mut P) -> Matched {
    seq(p, |p| Ok(p.not_at(|p| p.eolf())? && p.not_at(backslash_continuation)? && p.not_one(b" \t=(),;")?))
}

fn token(p: &mut P) -> Matched {
    seq(p, |p| Ok(token_start(p)? && p.star(token_char)?))
}

fn param(p: &mut P) -> Matched {
    p.node(Rule::Param, |p| p.identifier())
}

fn param_value(p: &mut P) -> Matched {
    p.node(Rule::ParamValue, |p| Ok(p.attempt(braced_expr)? || p.attempt(vector_expr)? || p.attempt(token)?))
}

fn param_value_pair(p: &mut P) -> Matched {
    seq(p, |p| Ok(param(p)? && sep(p)? && param_value(p)?))
}

fn param_value_pairs(p: &mut P) -> Matched {
    p.list(param_value_pair, sep)
}

fn cpl_token_value(p: &mut P) -> Matched {
    seq(p, |p| {
        Ok(p.not_at(|p| seq(p, |p| Ok(p.identifier()? && p.opt(leaders)? && p.one(b"=")?)))?
            && token_start(p)?
            && p.plus(token_char)?)
    })
}

fn cpl_param_value(p: &mut P) -> Matched {
    p.list(|p| Ok(p.attempt(braced_expr)? || p.attempt(vector_expr)? || p.attempt(cpl_token_value)?), |p| p.opt(leaders))
}

fn cpl_param_value_pairs(p: &mut P) -> Matched {
    p.list(|p| seq(p, |p| Ok(param(p)? && sep(p)? && cpl_param_value(p)?)), sep)
}

fn opt_sep(p: &mut P) -> Matched {
    p.opt(sep)
}

fn opt_sep_then(p: &mut P, rule: impl FnOnce(&mut P) -> Matched) -> Matched {
    p.opt(|p| seq(p, |p| Ok(sep(p)? && rule(p)?)))
}

fn must_newline(p: &mut P) -> Matched {
    p.must(newline, NEWLINE)
}

fn newline_or_ends(p: &mut P) -> Matched {
    Ok(p.attempt(newline)? || p.at(|p| p.istring(".ends"))?)
}

fn must_newline_or_ends(p: &mut P) -> Matched {
    p.must(newline_or_ends, NEWLINE)
}

fn dot_model_ako(p: &mut P) -> Matched {
    p.node(Rule::DotModelAko, |p| {
        seq(p, |p| {
            opt_sep(p)?;
            let condition = |p: &mut P| {
                seq(p, |p| Ok(p.istring(".model")? && sep(p)? && model_name(p)? && sep(p)? && p.istring("ako:")?))
            };
            if !condition(p)? {
                return Ok(false);
            }
            opt_sep(p)?;
            p.must(model_name, MODEL_NAME)?;
            opt_sep_then(p, dot_model_type)?;
            opt_sep_then(p, param_value_pairs)?;
            opt_sep(p)?;
            must_newline_or_ends(p)
        })
    })
}

fn dot_model_cpl(p: &mut P) -> Matched {
    p.node(Rule::DotModelCpl, |p| {
        seq(p, |p| {
            opt_sep(p)?;
            let condition = |p: &mut P| {
                seq(p, |p| {
                    Ok(p.istring(".model")? && sep(p)? && model_name(p)? && sep(p)? && p.istring("CPL")? && p.at(garbage_or_eolf)?)
                })
            };
            if !condition(p)? {
                return Ok(false);
            }
            opt_sep_then(p, cpl_param_value_pairs)?;
            opt_sep(p)?;
            must_newline_or_ends(p)
        })
    })
}

fn dot_model(p: &mut P) -> Matched {
    p.node(Rule::DotModel, |p| {
        seq(p, |p| {
            opt_sep(p)?;
            if !p.istring(".model")? {
                return Ok(false);
            }
            p.must(sep, SEP)?;
            p.must(model_name, MODEL_NAME)?;
            p.must(sep, SEP)?;
            p.must(dot_model_type, DOT_MODEL_TYPE)?;
            opt_sep_then(p, param_value_pairs)?;
            opt_sep(p)?;
            must_newline_or_ends(p)
        })
    })
}

fn dot_subckt_param_value_pair(p: &mut P) -> Matched {
    seq(p, |p| {
        Ok(p.not_at(eolf_comment)?
            && param(p)?
            && p.star(|p| p.space())?
            && p.opt(plus_continuation)?
            && p.one(b"=")?
            && p.opt(plus_continuation)?
            && p.star(|p| p.space())?
            && param_value(p)?)
    })
}

fn dot_subckt_params(p: &mut P) -> Matched {
    p.node(Rule::DotSubcktParams, |p| {
        let start = |p: &mut P| Ok(p.istring("params:")? || seq(p, |p| Ok(newline(p)? && p.istring(".param")?))?);
        Ok(p.opt(start)? && opt_sep(p)? && p.list(dot_subckt_param_value_pair, sep)?)
    })
}

fn dot_subckt_pin_name(p: &mut P) -> Matched {
    p.node(Rule::DotSubcktPinName, |p| {
        Ok(p.not_at(dot_subckt_params)?
            && p.not_at(eolf_comment)?
            && p.plus(|p| seq(p, |p| Ok(p.not_at(|p| p.space())? && p.any()?)))?)
    })
}

fn dot_subckt_end(p: &mut P) -> Matched {
    seq(p, |p| Ok(opt_sep(p)? && p.istring(".ends")? && p.until(newline)?))
}

fn dot_subckt(p: &mut P) -> Matched {
    p.node(Rule::DotSubckt, |p| {
        seq(p, |p| {
            opt_sep(p)?;
            if !p.istring(".subckt")? {
                return Ok(false);
            }
            p.must(sep, SEP)?;
            p.must(model_name, MODEL_NAME)?;
            opt_sep_then(p, |p| p.list(dot_subckt_pin_name, sep))?;
            opt_sep_then(p, dot_subckt_params)?;
            opt_sep(p)?;
            must_newline(p)?;
            p.must(|p| p.until_with(dot_subckt_end, spice_unit), SUBCKT_BODY)
        })
    })
}

fn model_unit(p: &mut P) -> Matched {
    p.node(Rule::ModelUnit, |p| {
        seq(p, |p| {
            Ok(p.star(comment_line)?
                && (p.attempt(dot_model_ako)? || p.attempt(dot_model_cpl)? || p.attempt(dot_model)? || p.attempt(dot_subckt)?))
        })
    })
}

fn dot_control(p: &mut P) -> Matched {
    seq(p, |p| Ok(opt_sep(p)? && p.istring(".control")? && p.until(|p| p.istring(".endc"))? && p.until(newline)?))
}

fn dot_title(p: &mut P) -> Matched {
    seq(p, |p| {
        Ok(opt_sep(p)?
            && p.istring(".title")?
            && sep(p)?
            && p.star(|p| seq(p, |p| Ok(p.not_at(newline)? && p.any()?)))?
            && newline(p)?)
    })
}

fn dot_include(p: &mut P) -> Matched {
    p.node(Rule::DotInclude, |p| {
        seq(p, |p| {
            Ok(opt_sep(p)?
                && p.istring(".inc")?
                && p.star(|p| seq(p, |p| Ok(p.not_at(garbage_or_eolf)? && p.any()?)))?
                && sep(p)?
                && (p.attempt(|p| {
                    Ok(p.one(b"\"")? && p.node(Rule::DotIncludePathWithoutQuotes, |p| p.star(|p| p.not_one(b"\"")))? && p.one(b"\"")?)
                })? || p.attempt(|p| {
                    Ok(p.one(b"'")? && p.node(Rule::DotIncludePathWithoutApostrophes, |p| p.star(|p| p.not_one(b"'")))? && p.one(b"'")?)
                })? || p.node(Rule::DotIncludePath, |p| p.star(|p| seq(p, |p| Ok(p.not_at(newline)? && p.any()?))))?)
                && opt_sep(p)?
                && newline(p)?)
        })
    })
}

fn dot_line(p: &mut P) -> Matched {
    seq(p, |p| Ok(opt_sep(p)? && p.one(b".")? && p.until(newline)?))
}

fn k_line(p: &mut P) -> Matched {
    seq(p, |p| {
        Ok(opt_sep(p)?
            && p.one(b"K")?
            && p.until(sep)?
            && p.one(b"L")?
            && p.until(sep)?
            && p.one(b"L")?
            && p.until(sep)?
            && p.until(newline)?)
    })
}

fn unknown_line(p: &mut P) -> Matched {
    p.node(Rule::UnknownLine, |p| {
        Ok(p.plus(|p| seq(p, |p| Ok(p.not_at(newline)? && p.any()?)))? && p.until(newline)?)
    })
}

fn spice_unit(p: &mut P) -> Matched {
    Ok(p.attempt(model_unit)?
        || p.attempt(dot_control)?
        || p.attempt(dot_title)?
        || p.attempt(dot_include)?
        || p.attempt(dot_line)?
        || p.attempt(k_line)?
        || p.attempt(|p| p.eol())?
        || p.attempt(unknown_line)?)
}

pub fn parse_unit(input: &str, source: &str, select: fn(Rule) -> bool) -> Result<Vec<Node<Rule>>, ParseError> {
    let mut p = Peg::with_selector(input, source, select);
    p.must(spice_unit, SPICE_UNIT)?;
    Ok(p.into_nodes())
}

pub fn parse_source(input: &str, source: &str, select: fn(Rule) -> bool) -> Result<Vec<Node<Rule>>, ParseError> {
    let mut p = Peg::with_selector(input, source, select);
    p.star(spice_unit)?;
    Ok(p.into_nodes())
}
