//! The built-in rule and variable database.
use crate::state::*;
use crate::util::*;
use std::rc::Rc;

pub const SUFFIXES: &str = ".out .a .ln .o .c .cc .C .cpp .p .f .F .m .r .y .l .ym .yl .s .S .mod .sym .def .h .info .dvi .tex .texinfo .texi .txinfo .w .ch .web .sh .elc .el";

const VARS: &[(&str, &str)] = &[
    ("AR", "ar"),
    ("ARFLAGS", "-rv"),
    ("AS", "as"),
    ("CC", "cc"),
    ("OBJC", "cc"),
    ("CXX", "g++"),
    ("CHECKOUT,v", "+$(if $(wildcard $@),,$(CO) $(COFLAGS) $< $@)"),
    ("CO", "co"),
    ("COFLAGS", ""),
    ("CPP", "$(CC) -E"),
    ("FC", "f77"),
    ("F77", "$(FC)"),
    ("F77FLAGS", "$(FFLAGS)"),
    ("GET", "get"),
    ("LD", "ld"),
    ("LEX", "lex"),
    ("LINT", "lint"),
    ("M2C", "m2c"),
    ("PC", "pc"),
    ("YACC", "yacc"),
    ("MAKEINFO", "makeinfo"),
    ("TEX", "tex"),
    ("TEXI2DVI", "texi2dvi"),
    ("WEAVE", "weave"),
    ("CWEAVE", "cweave"),
    ("TANGLE", "tangle"),
    ("CTANGLE", "ctangle"),
    ("RM", "rm -f"),
    ("LINK.o", "$(CC) $(LDFLAGS) $(TARGET_ARCH)"),
    ("COMPILE.c", "$(CC) $(CFLAGS) $(CPPFLAGS) $(TARGET_ARCH) -c"),
    ("LINK.c", "$(CC) $(CFLAGS) $(CPPFLAGS) $(LDFLAGS) $(TARGET_ARCH)"),
    ("COMPILE.m", "$(OBJC) $(OBJCFLAGS) $(CPPFLAGS) $(TARGET_ARCH) -c"),
    ("LINK.m", "$(OBJC) $(OBJCFLAGS) $(CPPFLAGS) $(LDFLAGS) $(TARGET_ARCH)"),
    ("COMPILE.cc", "$(CXX) $(CXXFLAGS) $(CPPFLAGS) $(TARGET_ARCH) -c"),
    ("COMPILE.C", "$(COMPILE.cc)"),
    ("COMPILE.cpp", "$(COMPILE.cc)"),
    ("LINK.cc", "$(CXX) $(CXXFLAGS) $(CPPFLAGS) $(LDFLAGS) $(TARGET_ARCH)"),
    ("LINK.C", "$(LINK.cc)"),
    ("LINK.cpp", "$(LINK.cc)"),
    ("YACC.y", "$(YACC) $(YFLAGS)"),
    ("LEX.l", "$(LEX) $(LFLAGS) -t"),
    ("YACC.m", "$(YACC) $(YFLAGS)"),
    ("LEX.m", "$(LEX) $(LFLAGS) -t"),
    ("COMPILE.f", "$(FC) $(FFLAGS) $(TARGET_ARCH) -c"),
    ("LINK.f", "$(FC) $(FFLAGS) $(LDFLAGS) $(TARGET_ARCH)"),
    ("COMPILE.F", "$(FC) $(FFLAGS) $(CPPFLAGS) $(TARGET_ARCH) -c"),
    ("LINK.F", "$(FC) $(FFLAGS) $(CPPFLAGS) $(LDFLAGS) $(TARGET_ARCH)"),
    ("COMPILE.r", "$(FC) $(FFLAGS) $(RFLAGS) $(TARGET_ARCH) -c"),
    ("LINK.r", "$(FC) $(FFLAGS) $(RFLAGS) $(LDFLAGS) $(TARGET_ARCH)"),
    ("COMPILE.def", "$(M2C) $(M2FLAGS) $(DEFFLAGS) $(TARGET_ARCH)"),
    ("COMPILE.mod", "$(M2C) $(M2FLAGS) $(MODFLAGS) $(TARGET_ARCH)"),
    ("COMPILE.p", "$(PC) $(PFLAGS) $(CPPFLAGS) $(TARGET_ARCH) -c"),
    ("LINK.p", "$(PC) $(PFLAGS) $(CPPFLAGS) $(LDFLAGS) $(TARGET_ARCH)"),
    ("LINK.s", "$(CC) $(ASFLAGS) $(LDFLAGS) $(TARGET_MACH)"),
    ("COMPILE.s", "$(AS) $(ASFLAGS) $(TARGET_MACH)"),
    ("LINK.S", "$(CC) $(ASFLAGS) $(CPPFLAGS) $(LDFLAGS) $(TARGET_MACH)"),
    ("COMPILE.S", "$(CC) $(ASFLAGS) $(CPPFLAGS) $(TARGET_MACH) -c"),
    ("PREPROCESS.S", "$(CPP) $(CPPFLAGS)"),
    ("PREPROCESS.F", "$(FC) $(FFLAGS) $(CPPFLAGS) $(TARGET_ARCH) -F"),
    ("PREPROCESS.r", "$(FC) $(FFLAGS) $(RFLAGS) $(TARGET_ARCH) -F"),
    ("LINT.c", "$(LINT) $(LINTFLAGS) $(CPPFLAGS) $(TARGET_ARCH)"),
    ("OUTPUT_OPTION", "-o $@"),
    (".LIBPATTERNS", "lib%.so lib%.a"),
];

const LINKCMD: &str = "$^ $(LOADLIBES) $(LDLIBS) -o $@";
/// suffix rules whose recipe is `$(X) $(OUTPUT_OPTION) $<`
const COMPILES: &[(&str, &str)] = &[
    (".c.o", "COMPILE.c"),
    (".cc.o", "COMPILE.cc"),
    (".C.o", "COMPILE.C"),
    (".cpp.o", "COMPILE.cpp"),
    (".p.o", "COMPILE.p"),
    (".f.o", "COMPILE.f"),
    (".F.o", "COMPILE.F"),
    (".m.o", "COMPILE.m"),
    (".r.o", "COMPILE.r"),
    (".F.f", "PREPROCESS.F"),
    (".r.f", "PREPROCESS.r"),
];
const LINKS: &[&str] = &["o", "s", "S", "c", "cc", "C", "cpp", "f", "F", "m", "p", "r"];
const SRULES: &[(&str, &str)] = &[
    (".mod", "$(COMPILE.mod) -o $@ -e $@ $^"),
    (".def.sym", "$(COMPILE.def) -o $@ $<"),
    (".sh", "cat $< >$@ \n chmod a+x $@"),
    (".s.o", "$(COMPILE.s) -o $@ $<"),
    (".S.o", "$(COMPILE.S) -o $@ $<"),
    (".mod.o", "$(COMPILE.mod) -o $@ $<"),
    (".y.ln", "$(YACC.y) $< \n $(LINT.c) -C$* y.tab.c \n $(RM) y.tab.c"),
    (".l.ln", "@$(RM) $*.c\n $(LEX.l) $< > $*.c\n$(LINT.c) -i $*.c -o $@\n $(RM) $*.c"),
    (".c.ln", "$(LINT.c) -C$* $<"),
    (".y.c", "$(YACC.y) $< \n mv -f y.tab.c $@"),
    (".l.c", "@$(RM) $@ \n $(LEX.l) $< > $@"),
    (".ym.m", "$(YACC.m) $< \n mv -f y.tab.c $@"),
    (".lm.m", "@$(RM) $@ \n $(LEX.m) $< > $@"),
    (".l.r", "$(LEX.l) $< > $@ \n mv -f lex.yy.r $@"),
    (".S.s", "$(PREPROCESS.S) $< > $@"),
    (".texinfo.info", "$(MAKEINFO) $(MAKEINFO_FLAGS) $< -o $@"),
    (".texi.info", "$(MAKEINFO) $(MAKEINFO_FLAGS) $< -o $@"),
    (".txinfo.info", "$(MAKEINFO) $(MAKEINFO_FLAGS) $< -o $@"),
    (".tex.dvi", "$(TEX) $<"),
    (".texinfo.dvi", "$(TEXI2DVI) $(TEXI2DVI_FLAGS) $<"),
    (".texi.dvi", "$(TEXI2DVI) $(TEXI2DVI_FLAGS) $<"),
    (".txinfo.dvi", "$(TEXI2DVI) $(TEXI2DVI_FLAGS) $<"),
    (".w.c", "$(CTANGLE) $< - $@"),
    (".web.p", "$(TANGLE) $<"),
    (".w.tex", "$(CWEAVE) $< - $@"),
    (".web.tex", "$(WEAVE) $<"),
];
const PRULES: &[(&str, &str, &str, bool)] = &[
    ("(%)", "%", "$(AR) $(ARFLAGS) $@ $<", false),
    ("%.out", "%", "@rm -f $@ \n cp $< $@", false),
    ("%.c", "%.w %.ch", "$(CTANGLE) $^ $@", false),
    ("%.tex", "%.w %.ch", "$(CWEAVE) $^ $@", false),
    ("%", "%,v", "$(CHECKOUT,v)", true),
    ("%", "RCS/%,v", "$(CHECKOUT,v)", true),
    ("%", "RCS/%", "$(CHECKOUT,v)", true),
    ("%", "s.%", "$(GET) $(GFLAGS) $(SCCS_OUTPUT_OPTION) $<", true),
    ("%", "SCCS/s.%", "$(GET) $(GFLAGS) $(SCCS_OUTPUT_OPTION) $<", true),
];

fn builtin_cmds(t: &str) -> Rc<Cmds> {
    Rc::new(Cmds { floc: None, text: [t.as_bytes(), b"\n"].concat(), prefix: b'\t', lines: Default::default() })
}

impl Make {
    pub fn define_default_vars(&mut self) {
        for (n, v) in VARS {
            self.set_global(n.as_bytes(), v.as_bytes(), Origin::Default, true);
        }
    }
    pub fn undefine_default_vars(&mut self) {
        for (n, v) in VARS {
            let same = self
                .lookup_global(n.as_bytes())
                .is_some_and(|x| x.borrow().origin == Origin::Default && x.borrow().value[..] == *v.as_bytes());
            if same {
                self.undefine(n.as_bytes(), Origin::Default, None)
            }
        }
    }
    pub fn set_default_suffixes(&mut self) {
        let f = self.enter(b".SUFFIXES");
        self.files[f].builtin = true;
        let list: &[u8] = if self.o.no_builtin_rules { b"" } else { SUFFIXES.as_bytes() };
        self.files[f].deps = self.parse_deps(list);
        let deps: Vec<Str> = self.files[f].deps.iter().map(|d| d.name.clone()).collect();
        for (i, d) in deps.iter().enumerate() {
            let id = self.enter(d);
            self.files[id].builtin = true;
            self.files[f].deps[i].file = Some(id)
        }
        self.set_global(b"SUFFIXES", list, Origin::Default, false);
    }
    pub fn install_suffix_rules(&mut self) {
        if self.o.no_builtin_rules {
            return;
        }
        let mut all: Vec<(String, String)> = Vec::new();
        for l in LINKS {
            all.push((format!(".{l}"), format!("$(LINK.{l}) {LINKCMD}")))
        }
        for (n, v) in COMPILES {
            all.push((n.to_string(), format!("$({v}) $(OUTPUT_OPTION) $<")))
        }
        for (n, c) in SRULES {
            all.push((n.to_string(), c.to_string()))
        }
        for (n, c) in all {
            let f = self.enter(n.as_bytes());
            // never displace a user's definition
            if self.files[f].cmds.is_none() && !self.files[f].is_target {
                self.files[f].cmds = Some(builtin_cmds(&c));
                self.files[f].builtin = true
            }
        }
    }
    pub fn install_pattern_rules(&mut self) {
        if self.o.no_builtin_rules {
            return;
        }
        for (t, d, c, term) in PRULES {
            let deps = d.split(' ').map(|d| Dep::new(s(d.as_bytes()))).collect();
            self.add_pattern_rule(
                vec![Pat::new(t.as_bytes())],
                vec![s(t.as_bytes())],
                deps,
                Some(builtin_cmds(c)),
                *term,
                false,
                true,
            );
        }
    }
}
