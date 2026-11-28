//! kode-codegen — the smallest Kode backend: LLVM IR in, native object out.
//!
//! It replaces `clang -c` with a program that does only what Kode needs: parse the
//! textual IR the compiler already emits, verify it, run the requested
//! optimisation pipeline for the module's target, verify again, and write an
//! object file.
//!
//!   kode-codegen -o hello.o hello.ll
//!   kode-codegen -o hello.o -O0 --triple aarch64-unknown-linux-gnu hello.ll
//!   kode-codegen --json ...          one JSON object per diagnostic, on stderr
//!
//! Everything it uses is the LLVM C API: `LLVMParseIRInContext`,
//! `LLVMVerifyModule`, `LLVMCreateTargetMachine`, `LLVMRunPasses`,
//! `LLVMTargetMachineEmitToFile`. No C frontend, no shell, no files of its own.
//!
//! Exit codes, so a caller never has to read prose:
//!   0 success   2 usage   3 input or parse   4 verification   5 target
//!   6 optimisation pipeline   7 object file
//!
//! C rather than Rust on purpose: this is the only part of Kode that talks to
//! LLVM, the C API is the stable one, and a Rust wrapper would add a binding
//! crate, a build-time `llvm-config` dependency and a second copy of the version
//! negotiation for no measurable benefit. It is checked against the compiler's
//! own conformance suite, not against its own unit tests.

#include <llvm-c/Analysis.h>
#include <llvm-c/Core.h>
#include <llvm-c/Error.h>
#include <llvm-c/ErrorHandling.h>
#include <llvm-c/IRReader.h>
#include <llvm-c/Target.h>
#include <llvm-c/TargetMachine.h>
#include <llvm-c/Transforms/PassBuilder.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

enum {
  EXIT_USAGE = 2,
  EXIT_INPUT = 3,
  EXIT_VERIFY = 4,
  EXIT_TARGET = 5,
  EXIT_PIPELINE = 6,
  EXIT_EMIT = 7
};

static int json = 0;
static const char *stage = "init";

// One diagnostic, in the shape the CLI's --format=json uses: a stage, a message,
// and nothing that a caller has to parse out of prose.
static int fail(const char *message) {
  if (json) {
    fprintf(stderr, "{\"tool\":\"kode-codegen\",\"stage\":\"%s\",\"message\":\"", stage);
    for (const char *p = message; *p; p++) {
      if (*p == '"' || *p == '\\')
        fputc('\\', stderr);
      if (*p == '\n') {
        fputs("\\n", stderr);
        continue;
      }
      fputc(*p, stderr);
    }
    fputs("\"}\n", stderr);
  } else {
    fprintf(stderr, "kode-codegen: %s: %s\n", stage, message);
  }
  return 1;
}

static void usage(void) {
  fprintf(stderr,
          "usage: kode-codegen -o <object> [-O0|-O1|-O2|-O3|-Os|-Oz] [--triple T]\n"
          "                    [--cpu C] [--features F] [--json] [--no-verify] <file.ll>\n");
}

static int take(const char **what, int argc, char **argv, int *i) {
  if (*i + 1 >= argc) {
    fprintf(stderr, "kode-codegen: %s needs a value\n", *what);
    return 0;
  }
  *i += 1;
  *what = argv[*i];
  return 1;
}

// Every optimisation profile the LLVM pipeline knows, spelled the way the Kode
// compiler spells it. An unknown flag is a usage error, not a silent -O2: a
// benchmark that asked for -Oz and got -O2 measures the wrong thing.
static const char *pipeline_for(const char *flag) {
  if (strcmp(flag, "-O0") == 0) return "default<O0>";
  if (strcmp(flag, "-O1") == 0) return "default<O1>";
  if (strcmp(flag, "-O2") == 0) return "default<O2>";
  if (strcmp(flag, "-O3") == 0) return "default<O3>";
  if (strcmp(flag, "-Os") == 0) return "default<Os>";
  if (strcmp(flag, "-Oz") == 0) return "default<Oz>";
  return NULL;
}

// Verify, and say which verification failed: a module that parses but does not
// verify is a compiler bug, and the stage name is how a bug report says so.
static int verify(LLVMModuleRef mod, const char *when) {
  char *message = NULL;
  if (LLVMVerifyModule(mod, LLVMReturnStatusAction, &message)) {
    char buffer[512];
    snprintf(buffer, sizeof buffer, "the module failed verification %s: %s", when,
             message ? message : "no detail");
    LLVMDisposeMessage(message);
    return fail(buffer) ? EXIT_VERIFY : EXIT_VERIFY;
  }
  LLVMDisposeMessage(message);
  return 0;
}

int main(int argc, char **argv) {
  const char *input = NULL;
  const char *output = NULL;
  const char *triple = NULL;
  const char *cpu = "generic";
  const char *features = "";
  const char *opt = "default<O2>";
  int check_after_optimising = 1;

  for (int i = 1; i < argc; i++) {
    const char *a = argv[i];
    if (strcmp(a, "-o") == 0) {
      if (!take(&output, argc, argv, &i))
        return EXIT_USAGE;
    } else if (strcmp(a, "--triple") == 0) {
      if (!take(&triple, argc, argv, &i))
        return EXIT_USAGE;
    } else if (strcmp(a, "--cpu") == 0) {
      if (!take(&cpu, argc, argv, &i))
        return EXIT_USAGE;
    } else if (strcmp(a, "--features") == 0) {
      if (!take(&features, argc, argv, &i))
        return EXIT_USAGE;
    } else if (strcmp(a, "--json") == 0) {
      json = 1;
    } else if (strcmp(a, "--no-verify") == 0) {
      // Only for diagnosing a verification failure itself: a release build never
      // passes this.
      check_after_optimising = 0;
    } else if (strcmp(a, "--version") == 0 || strcmp(a, "-V") == 0) {
      // Shaped like clang's line on purpose: `kode doctor` reads the version to
      // decide whether the backend understands the IR this compiler emits, and
      // the number that matters is LLVM's, not this tool's.
      unsigned major = 0, minor = 0, patch = 0;
      LLVMGetVersion(&major, &minor, &patch);
      printf("kode-codegen version %u.%u.%u (LLVM %u.%u.%u, X86 AArch64)\n", major,
             minor, patch, major, minor, patch);
      return 0;
    } else if (a[0] == '-' && a[1] == 'O') {
      const char *wanted = pipeline_for(a);
      if (!wanted) {
        stage = "options";
        char buffer[128];
        snprintf(buffer, sizeof buffer,
                 "unknown optimisation level %s; use -O0, -O1, -O2, -O3, -Os or -Oz", a);
        return fail(buffer) ? EXIT_USAGE : EXIT_USAGE;
      }
      opt = wanted;
    } else if (a[0] == '-' && a[1] != '\0') {
      stage = "options";
      return fail("unknown option (see --help for the accepted flags)") ? EXIT_USAGE
                                                                       : EXIT_USAGE;
    } else if (!input) {
      input = a;
    } else {
      stage = "options";
      return fail("more than one input file") ? EXIT_USAGE : EXIT_USAGE;
    }
  }
  if (!input || !output) {
    usage();
    return EXIT_USAGE;
  }

  // LLVM prints its own diagnostics through this hook; keep them off stdout.
  LLVMEnablePrettyStackTrace();

  // This build carries only X86 and AArch64; these register exactly what it has.
  // Without them every triple is "unknown" — the failure that tells you a code
  // generator was linked against LLVM but never initialised it.
  LLVMInitializeAllTargetInfos();
  LLVMInitializeAllTargets();
  LLVMInitializeAllTargetMCs();
  LLVMInitializeAllAsmPrinters();
  LLVMInitializeAllAsmParsers();

  stage = "parse";
  LLVMMemoryBufferRef buffer = NULL;
  char *err = NULL;
  if (LLVMCreateMemoryBufferWithContentsOfFile(input, &buffer, &err)) {
    fail(err ? err : "cannot read the input");
    LLVMDisposeMessage(err);
    return EXIT_INPUT;
  }

  LLVMContextRef ctx = LLVMContextCreate();
  LLVMModuleRef mod = NULL;
  if (LLVMParseIRInContext(ctx, buffer, &mod, &err)) {
    fail(err ? err : "the module could not be parsed");
    LLVMDisposeMessage(err);
    LLVMContextDispose(ctx);
    return EXIT_INPUT;
  }

  stage = "verify";
  int code = verify(mod, "before optimisation");
  if (code)
    goto done;

  // The module names its own triple (Kode emits one), so an explicit --triple is
  // an override, not a requirement. A module without one is an error here: the
  // code generator must not guess what it is compiling for.
  const char *module_triple = LLVMGetTarget(mod);
  if (triple && triple[0]) {
    LLVMSetTarget(mod, triple);
  } else if (!module_triple || !module_triple[0]) {
    stage = "target";
    fail("the module has no target triple and none was given");
    code = EXIT_TARGET;
    goto done;
  }
  const char *effective = LLVMGetTarget(mod);

  stage = "target";
  LLVMTargetRef target = NULL;
  if (LLVMGetTargetFromTriple(effective, &target, &err)) {
    fail(err ? err : "unknown target triple");
    LLVMDisposeMessage(err);
    err = NULL;
    code = EXIT_TARGET;
    goto done;
  }

  stage = "machine";
  LLVMTargetMachineRef tm =
      LLVMCreateTargetMachine(target, effective, cpu, features,
                              LLVMCodeGenLevelDefault, LLVMRelocPIC,
                              LLVMCodeModelDefault);
  if (!tm) {
    fail("cannot create a target machine for this triple");
    code = EXIT_TARGET;
    goto done;
  }

  stage = "optimize";
  LLVMPassBuilderOptionsRef passes = LLVMCreatePassBuilderOptions();
  LLVMErrorRef pass_err = LLVMRunPasses(mod, opt, tm, passes);
  LLVMDisposePassBuilderOptions(passes);
  if (pass_err) {
    char *msg = LLVMGetErrorMessage(pass_err);
    fail(msg ? msg : "the optimisation pipeline failed");
    LLVMDisposeErrorMessage(msg);
    LLVMDisposeTargetMachine(tm);
    code = EXIT_PIPELINE;
    goto done;
  }

  // Verifying again catches a pass that broke the module, which is the failure
  // mode that produces an object the linker accepts and the program does not.
  if (check_after_optimising) {
    stage = "verify";
    code = verify(mod, "after optimisation");
    if (code) {
      LLVMDisposeTargetMachine(tm);
      goto done;
    }
  }

  // Emit beside the destination and rename, so a killed build never leaves a
  // truncated object file for the linker to read.
  stage = "emit";
  {
    char *temporary = malloc(strlen(output) + 32);
    if (!temporary) {
      fail("out of memory");
      LLVMDisposeTargetMachine(tm);
      code = EXIT_EMIT;
      goto done;
    }
    sprintf(temporary, "%s.tmp%d", output, (int)getpid());
    if (LLVMTargetMachineEmitToFile(tm, mod, temporary, LLVMObjectFile, &err)) {
      fail(err ? err : "cannot write the object file");
      LLVMDisposeMessage(err);
      err = NULL;
      remove(temporary);
      free(temporary);
      LLVMDisposeTargetMachine(tm);
      code = EXIT_EMIT;
      goto done;
    }
    if (rename(temporary, output) != 0) {
      fail("cannot move the finished object file into place");
      remove(temporary);
      free(temporary);
      LLVMDisposeTargetMachine(tm);
      code = EXIT_EMIT;
      goto done;
    }
    free(temporary);
  }
  LLVMDisposeTargetMachine(tm);

done:
  LLVMDisposeModule(mod);
  LLVMContextDispose(ctx);
  LLVMDisposeMessage(err);
  return code;
}
