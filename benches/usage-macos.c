#include <libproc.h>
#include <mach/mach_time.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/resource.h>
#include <time.h>

static void sample(pid_t pid, mach_timebase_info_data_t scale) {
    struct rusage_info_v6 r;
    if (proc_pid_rusage(pid, RUSAGE_INFO_V6, (rusage_info_t *)&r)) {
        perror("proc_pid_rusage");
        exit(1);
    }
    printf("%d %llu %llu %llu %llu %llu %llu %llu %llu\n", pid, r.ri_proc_start_abstime,
           clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW),
           (r.ri_user_time + r.ri_system_time) * scale.numer / scale.denom,
           r.ri_energy_nj, r.ri_phys_footprint, r.ri_pkg_idle_wkups,
           r.ri_instructions, r.ri_interrupt_wkups);
    pid_t children[64];
    int n = proc_listchildpids(pid, children, sizeof children);
    if (n < 0 || n >= 64) {
        fprintf(stderr, "incomplete process tree (%d)\n", n);
        exit(1);
    }
    for (int i = 0; i < n; ++i) sample(children[i], scale);
}

int main(int argc, char **argv) {
    mach_timebase_info_data_t scale;
    if (argc != 2 || atoi(argv[1]) <= 1 || mach_timebase_info(&scale)) return 1;
    sample(atoi(argv[1]), scale);
}
