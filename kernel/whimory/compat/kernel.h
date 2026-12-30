#pragma once
/* Only one thing at a time runs here. */
struct mutex { char unused; };
#define mutex_init(m) ((void)(m))
#define mutex_lock(m) ((void)(m))
#define mutex_unlock(m) ((void)(m))
#define current_tick 0
