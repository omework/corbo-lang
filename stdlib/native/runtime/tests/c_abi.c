#include "corbo/runtime.h"
#include <assert.h>
int main(void) {
  CorboRuntimeConfig config = {CORBO_RUNTIME_ABI_VERSION, 1, 4096};
  CorboRuntime *runtime = corbo_runtime_open(config);
  CorboStack *stack = corbo_stack_open(4096);
  CorboAddress value = corbo_stack_reserve(stack, 8, 8, 0);
  uint64_t *number = corbo_address_access(stack, value, 0, 8, 8);
  *number = 42;
  if (*number != 42 || corbo_runtime_abi_version() != CORBO_RUNTIME_ABI_VERSION)
    return 1;
  CorboAddress holder = corbo_stack_reserve(stack, 16, 8, 0);
  CorboAddress empty = corbo_address_derive(stack, value, 0, 0, 8);
  CorboPositionBinding position = {{stack, empty}, {stack, value}};
  corbo_position_binding_set(stack, holder, 0, position);
  CorboBinding prepared = corbo_position_prepare(stack, holder, 0, 8, 8);
  position = corbo_position_commit(stack, holder, 0, prepared);
  if (corbo_address_info(stack, position.current.address).size != 8 ||
      position.growth_limit.address.slot != value.slot)
    return 2;
  /* A component and its sequence descriptor can start at the same byte.
     Installing and clearing the component must preserve growth authority. */
  CorboCell field = {1, 0, 16, 8};
  CorboOperand temporary = {stack, holder, 0, 0, 0};
  corbo_cell_set(stack, holder, field, temporary);
  CorboOperand saved = corbo_cell_get(stack, holder, field);
  if (saved.stack || saved.is_constant)
    return 3;
  temporary = (CorboOperand){0};
  corbo_cell_set(stack, holder, field, temporary);
  saved = corbo_cell_get(stack, holder, field);
  if (saved.stack || saved.is_constant ||
      corbo_position_binding(stack, holder, 0).growth_limit.address.slot != value.slot)
    return 4;
  /* A one-byte position has room for only the value. */
  CorboAddress byte = corbo_stack_reserve(stack, 1, 1, 0);
  CorboCell tiny = {2, 0, 1, 1};
  CorboOperand remote = {stack, byte, 0, 0, 0};
  corbo_cell_set(stack, holder, tiny, remote);
  saved = corbo_cell_get(stack, holder, tiny);
  if (saved.address.slot != byte.slot || saved.stack != stack)
    return 5;
  corbo_cell_set(stack, byte, tiny, remote);
  if (corbo_cell_get(stack, byte, tiny).stack)
    return 6;
  corbo_stack_release(stack, holder);
  corbo_stack_release(stack, byte);
  corbo_stack_set_reclaim_threshold(stack, UINT64_MAX);
  corbo_stack_release(stack, value);
  if (!corbo_stack_info(stack).committed_bytes) return 7;
  corbo_stack_set_reclaim_threshold(stack, 0);
  if (corbo_stack_info(stack).committed_bytes) return 8;
  CorboAddress root;
  CorboStack *segment = corbo_static_reserve(stack, 8, 8, 0, &root);
  const CorboStaticAddress key =
      corbo_static_publish((CorboBinding){segment, root}, NULL, 0);
  corbo_stack_close(stack);
  if (corbo_static_resolve(key).stack != segment) return 9;
  if (!corbo_static_free(key) || corbo_static_resolve(key).stack ||
      corbo_static_free(key)) return 10;
  corbo_runtime_close(runtime);
  return 0;
}
