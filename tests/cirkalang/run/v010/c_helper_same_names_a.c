/* C side of c_helper_same_names_a.cirka (BUG-0290). c_helper_same_names_b.c
 * defines the same three symbols with other values: each program must see
 * the definitions of its own helper, also when the interpreter runs both
 * programs in one process. bug0290_value calls bug0290_inner through its
 * exported name, so a helper of another program must not capture that call
 * either. */
long bug0290_data = 1100;

int bug0290_inner(void) { return 11; }

int bug0290_value(void) { return bug0290_inner() + 100; }
