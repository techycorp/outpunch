/* Probe for spec/claims/ruby_gvl_claim_spec.rb: calls Ruby's C API directly, so the claim specs
 * observe Ruby itself, not the outpunch binding. Built into a temporary directory by the spec's
 * real value. Each blocking call signals that its function was entered by writing one byte to a
 * file descriptor the spec gives, so the spec interrupts only once the thread is blocked. */
#include <ruby.h>
#include <ruby/thread.h>
#include <poll.h>
#include <time.h>
#include <unistd.h>

static void *mark_ran(void *flag) { *(int *)flag = 1; return NULL; }
static void ignore_ubf(void *arg) { (void)arg; }

static double now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec * 1e3 + ts.tv_nsec / 1e6;
}

static void signal_entered(int fd) {
    char c = 'e';
    if (write(fd, &c, 1) != 1) { /* the spec then waits out its bound and fails */ }
}

/* With pending = true, Thread#wakeup on the current thread leaves an interrupt pending, with
 * no Ruby code (so no interrupt check) before the call. Returns whether the function ran. */
static VALUE call_after_wakeup(VALUE self, VALUE pending) {
    int ran = 0;
    if (RTEST(pending)) rb_thread_wakeup(rb_thread_current());
    rb_thread_call_without_gvl2(mark_ran, &ran, ignore_ubf, NULL);
    return ran ? Qtrue : Qfalse;
}

/* Holds the GVL for ms milliseconds without checking interrupts, then calls. Returns whether
 * the function ran. */
static VALUE call_after_holding_gvl(VALUE self, VALUE ms) {
    int ran = 0;
    double end = now_ms() + NUM2DBL(ms);
    while (now_ms() < end) {}
    rb_thread_call_without_gvl2(mark_ran, &ran, ignore_ubf, NULL);
    return ran ? Qtrue : Qfalse;
}

struct hold { int entered_fd, go_fd; int ms; };

/* Signals entry, then waits up to ms for a byte on go_fd; the unblocking function is ignored. */
static void *wait_for_go(void *arg) {
    struct hold *h = arg;
    struct pollfd p = { h->go_fd, POLLIN, 0 };
    signal_entered(h->entered_fd);
    (void)poll(&p, 1, h->ms);
    return NULL;
}

static int first_returned, pending_ran, pending_returned;

/* Leaves an exception pending at the entry of a rb_thread_call_without_gvl2 call: the first call
 * blocks (ignoring its unblocking function) until the spec, having called Thread#raise on this
 * thread, writes to go_fd; this function then makes a second call with no interrupt check in
 * between, and records whether its function ran and whether it returned, before
 * rb_thread_check_ints. */
static VALUE call_with_raise_pending(VALUE self, VALUE entered_fd, VALUE go_fd, VALUE ms) {
    struct hold h = { NUM2INT(entered_fd), NUM2INT(go_fd), NUM2INT(ms) };
    int ran = 0;
    first_returned = 0; pending_ran = 0; pending_returned = 0;
    rb_thread_call_without_gvl2(wait_for_go, &h, ignore_ubf, NULL);
    first_returned = 1;
    rb_thread_call_without_gvl2(mark_ran, &ran, ignore_ubf, NULL);
    pending_ran = ran;
    pending_returned = 1;
    rb_thread_check_ints();
    return Qnil;
}

/* [first call returned, second call's function ran, second call returned] */
static VALUE last_pending(VALUE self) {
    return rb_ary_new_from_args(3, first_returned ? Qtrue : Qfalse, pending_ran ? Qtrue : Qfalse,
                                pending_returned ? Qtrue : Qfalse);
}

static volatile int unblocked;
static int func_returned, gvl2_returned, after_check;

struct block { int entered_fd; long ms; };

static void *wait_until_unblocked(void *arg) {
    struct block *b = arg;
    signal_entered(b->entered_fd);
    for (long n = b->ms; !unblocked && n > 0; n--) usleep(1000);
    func_returned = 1;
    return NULL;
}
static void unblock(void *arg) { (void)arg; unblocked = 1; }

/* Blocks without the GVL for up to ms milliseconds or until the unblocking function is called,
 * records that rb_thread_call_without_gvl2 returned, then calls rb_thread_check_ints, as the
 * outpunch binding does. */
static VALUE block_then_check_ints(VALUE self, VALUE ms, VALUE entered_fd) {
    struct block b = { NUM2INT(entered_fd), NUM2LONG(ms) };
    unblocked = 0; func_returned = 0; gvl2_returned = 0; after_check = 0;
    rb_thread_call_without_gvl2(wait_until_unblocked, &b, unblock, NULL);
    gvl2_returned = 1;
    rb_thread_check_ints();
    after_check = 1;
    return Qnil;
}

/* [unblocking function called, function returned, rb_thread_call_without_gvl2 returned,
 *  rb_thread_check_ints returned] */
static VALUE last_block(VALUE self) {
    return rb_ary_new_from_args(4, unblocked ? Qtrue : Qfalse, func_returned ? Qtrue : Qfalse,
                                gvl2_returned ? Qtrue : Qfalse, after_check ? Qtrue : Qfalse);
}

void Init_gvl_probe(void) {
    VALUE m = rb_define_module("GvlProbe");
    rb_define_module_function(m, "call_after_wakeup", call_after_wakeup, 1);
    rb_define_module_function(m, "call_after_holding_gvl", call_after_holding_gvl, 1);
    rb_define_module_function(m, "call_with_raise_pending", call_with_raise_pending, 3);
    rb_define_module_function(m, "last_pending", last_pending, 0);
    rb_define_module_function(m, "block_then_check_ints", block_then_check_ints, 2);
    rb_define_module_function(m, "last_block", last_block, 0);
}
