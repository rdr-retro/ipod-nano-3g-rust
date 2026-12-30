#pragma once
/* The FTL has whole power cuts in mind: it is told to write the data and then
 * the tables with ftl_sync(). No bootloader, no disks with numbers. */
#define IF_MD_NONVOID(x) void
#define IF_MD(...)
#define NAND_CHECK_LEFT_OUT
/* From src/flash.rs. While it is 0 nothing is erased or programmed. */
extern const unsigned char flash_may_write;
