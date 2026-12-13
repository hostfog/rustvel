<script setup>
// A labelled input with its validation message: <Field label="Email" type="email" v-model="form.email" :error="form.errors.email" />
defineProps({ label: String, error: String });
const model = defineModel();
</script>

<template>
  <label>
    {{ label }}
    <input v-model="model" v-bind="$attrs" />
  </label>
  <p v-if="error" class="error">{{ error }}</p>
</template>
